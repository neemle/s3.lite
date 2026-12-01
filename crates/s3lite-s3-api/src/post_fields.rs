//! The text fields of a POST object form. s3s parses the form but hands the operation only the fields it has a typed slot
//! for (no `tagging`, no `x-amz-security-token`, no legacy extension fields, and the parsed policy is lost on the way, see
//! the spec node "W11 s3s: POST object"). The fields precede the file in the body: the front reads the head of the body up
//! to the file part, parks the text fields in the request extensions and replays the bytes to s3s untouched.
use bytes::Bytes;
use futures::{Stream, StreamExt, channel::mpsc};
use http_body_util::{combinators::UnsyncBoxBody, BodyExt, StreamBody};
use axum::body::Body;
use hyper::body::Frame;
use std::collections::HashMap;
use std::convert::Infallible;
use std::task::Poll;

/// The text fields of the form by lower-case name (the way s3s keys them).
#[derive(Clone, Default)]
pub(crate) struct FormFields(pub HashMap<String, String>);

pub(crate) type ReplayBody = UnsyncBoxBody<Bytes, axum::Error>;

/// More than this before the file part and the fields are not captured (s3s enforces its own form limits).
const HEAD_LIMIT: usize = 4 << 20;

/// The boundary of a `multipart/form-data` request, none for any other request.
pub(crate) fn boundary_of<B>(req: &hyper::Request<B>) -> Option<String> {
    let ct = req.headers().get(http::header::CONTENT_TYPE)?.to_str().ok()?;
    if req.method() != http::Method::POST || !ct.trim_start().to_ascii_lowercase().starts_with("multipart/form-data") {
        return None;
    }
    multer::parse_boundary(ct).ok()
}

/// The request with the fields captured into its extensions and its body replayed from the bytes read so far.
pub(crate) async fn capture(req: hyper::Request<Body>, boundary: &str) -> hyper::Request<ReplayBody> {
    let (mut parts, mut body) = req.into_parts();
    let (frames, fields) = read_fields(&mut body, boundary).await;
    parts.extensions.insert(fields);
    let replay = futures::stream::iter(frames).chain(futures::stream::unfold(body, |mut body| async move {
        body.frame().await.map(|frame| (frame, body))
    }));
    hyper::Request::from_parts(parts, StreamBody::new(replay).boxed_unsync())
}

/// Refuses control characters in captured form fields. The tagging field is XML and can contain line breaks.
pub(crate) fn has_control_character(req: &hyper::Request<ReplayBody>) -> bool {
    req.extensions().get::<FormFields>().is_some_and(|form| {
        form.0.iter().any(|(name, value)| {
            value.chars().any(|character| {
                character.is_control()
                    && character != '\t'
                    && !(name == "tagging" && matches!(character, '\r' | '\n'))
            })
        })
    })
}

/// Parse one frame at a time so the parser can stop at the actual file header before the next frame is read.
async fn read_fields(body: &mut Body, boundary: &str) -> (Vec<Result<Frame<Bytes>, axum::Error>>, FormFields) {
    let mut frames = Vec::new();
    let (sender, input) = mpsc::unbounded();
    let mut parser = std::pin::pin!(parse_fields(input, boundary));
    let mut remaining = HEAD_LIMIT;
    while remaining > 0 {
        if let Poll::Ready(fields) = futures::poll!(&mut parser) {
            return (frames, fields);
        }
        let Some(frame) = body.frame().await else {
            break;
        };
        match frame {
            Ok(frame) => {
                if let Some(data) = frame.data_ref() {
                    let len = data.len().min(remaining);
                    remaining -= len;
                    // The pending parser still owns the receiver.
                    crate::sure::sure(sender.unbounded_send(Ok(data.slice(..len))));
                }
                frames.push(Ok(frame));
            }
            Err(error) => {
                frames.push(Err(error));
                break;
            }
        }
    }
    drop(sender);
    (frames, parser.await)
}

async fn parse_fields(input: impl Stream<Item = Result<Bytes, Infallible>> + Send, boundary: &str) -> FormFields {
    let mut form = multer::Multipart::new(input, boundary);
    let mut fields = HashMap::new();
    while let Ok(Some(field)) = form.next_field().await {
        if field.file_name().is_some() {
            break; // the file is the last part
        }
        let Some(name) = field.name().map(str::to_ascii_lowercase) else { continue };
        let Ok(value) = field.text().await else { break };
        fields.insert(name, value);
    }
    FormFields(fields)
}

#[cfg(test)]
mod tests;
