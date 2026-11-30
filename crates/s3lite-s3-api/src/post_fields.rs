//! The text fields of a POST object form. s3s parses the form but hands the operation only the fields it has a typed slot
//! for (no `tagging`, no `x-amz-security-token`, no legacy extension fields, and the parsed policy is lost on the way, see
//! the spec node "W11 s3s: POST object"). The fields precede the file in the body: the front reads the head of the body up
//! to the file part, parks the text fields in the request extensions and replays the bytes to s3s untouched.
use bytes::{Bytes, BytesMut};
use futures::StreamExt;
use http_body_util::{combinators::UnsyncBoxBody, BodyExt, StreamBody};
use axum::body::Body;
use hyper::body::Frame;
use std::collections::HashMap;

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
    let (frames, head) = read_head(&mut body).await;
    parts.extensions.insert(FormFields(parse_fields(head, boundary).await));
    let replay = futures::stream::iter(frames).chain(futures::stream::unfold(body, |mut body| async move {
        body.frame().await.map(|frame| (frame, body))
    }));
    hyper::Request::from_parts(parts, StreamBody::new(replay).boxed_unsync())
}

/// Whether a text field of the captured form holds a control character: no field of a form takes one, and the message of the policy
/// check that echoes it would be an XML document that cannot be written.
pub(crate) fn has_control_character(req: &hyper::Request<ReplayBody>) -> bool {
    req.extensions().get::<FormFields>().is_some_and(|form| form.0.values().any(|value| value.chars().any(|character| character.is_control() && character != '\t')))
}

/// The frames read until the header of the first file part is complete (or the limit / the end), and their data.
async fn read_head(body: &mut Body) -> (Vec<Result<Frame<Bytes>, axum::Error>>, Bytes) {
    let (mut frames, mut head) = (Vec::new(), BytesMut::new());
    while head.len() < HEAD_LIMIT && !file_part_header_done(&head) {
        match body.frame().await {
            Some(Ok(frame)) => {
                frame.data_ref().into_iter().for_each(|data| head.extend_from_slice(data));
                frames.push(Ok(frame));
            }
            Some(Err(error)) => {
                frames.push(Err(error));
                break;
            }
            None => break,
        }
    }
    (frames, head.freeze())
}

fn file_part_header_done(head: &[u8]) -> bool {
    let lower = head.to_ascii_lowercase();
    let Some(at) = find(&lower, b"filename=") else { return false };
    find(&lower[at..], b"\r\n\r\n").is_some()
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

async fn parse_fields(head: Bytes, boundary: &str) -> HashMap<String, String> {
    let stream = futures::stream::once(async move { Ok::<_, std::io::Error>(head) });
    let mut form = multer::Multipart::new(stream, boundary.to_string());
    let mut fields = HashMap::new();
    while let Ok(Some(field)) = form.next_field().await {
        if field.file_name().is_some() {
            break; // the file is the last part
        }
        let Some(name) = field.name().map(str::to_ascii_lowercase) else { continue };
        let Ok(value) = field.text().await else { break };
        fields.insert(name, value);
    }
    fields
}

#[cfg(test)]
mod tests;
