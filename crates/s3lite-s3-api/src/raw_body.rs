//! The original XML of requests whose handlers require a digest. The front captures plain bodies for these
//! operations and replays them to s3s, which consumes the bytes when it parses the DTO.
use crate::cfg_digest::RawBody;
use crate::post_fields::ReplayBody;
use bytes::{Bytes, BytesMut};
use futures::StreamExt;
use http_body_util::{BodyExt, StreamBody};
use axum::body::Body;

/// The existing capture limit for the bucket configuration endpoints.
const LIMIT: u64 = 2 << 20;

/// An XML operation with a plain body of a known, bounded size.
pub(crate) fn wants<B>(req: &hyper::Request<B>) -> bool {
    let limit = req
        .uri()
        .query()
        .unwrap_or("")
        .split('&')
        .filter_map(|pair| s3lite_urlkit::query_unescape(pair.split_once('=').map_or(pair, |(key, _)| key)).ok())
        .find_map(|key| match (req.method(), key.as_str()) {
            (&http::Method::PUT, "lifecycle" | "cors") => Some(LIMIT),
            (&http::Method::PUT, "legal-hold" | "retention") => Some(crate::s3conf::XML_MAX_BODY_SIZE as u64),
            (&http::Method::POST, "delete") => Some(crate::delete_multi::MAX_BODY as u64),
            _ => None,
        });
    limit.is_some_and(|limit| length(req.headers()).is_some_and(|length| length <= limit))
        && plain(req.headers())
}

fn length(headers: &http::HeaderMap) -> Option<u64> {
    headers.get(http::header::CONTENT_LENGTH)?.to_str().ok()?.parse().ok()
}

/// Not aws-chunked: the bytes on the wire are the document.
fn plain(headers: &http::HeaderMap) -> bool {
    let sha = headers
        .get("x-amz-content-sha256")
        .and_then(|header_value| header_value.to_str().ok())
        .unwrap_or("");
    let encoding = headers
        .get(http::header::CONTENT_ENCODING)
        .and_then(|header_value| header_value.to_str().ok())
        .unwrap_or("");
    !sha.starts_with("STREAMING-") && !encoding.contains("aws-chunked")
}

/// The request with its body bytes in the extensions and its body replayed from the frames read.
pub(crate) async fn capture(req: hyper::Request<Body>) -> hyper::Request<ReplayBody> {
    let (mut parts, mut body) = req.into_parts();
    let want = length(&parts.headers).unwrap_or(0);
    let (mut frames, mut bytes) = (Vec::new(), BytesMut::new());
    while (bytes.len() as u64) < want {
        match body.frame().await {
            Some(Ok(frame)) => {
                frame.data_ref().into_iter().for_each(|data| bytes.extend_from_slice(data));
                frames.push(Ok(frame));
            }
            Some(Err(error)) => {
                frames.push(Err(error));
                break;
            }
            None => break,
        }
    }
    if bytes.len() as u64 == want {
        parts.extensions.insert(RawBody(Bytes::from(bytes)));
    }
    let replay = futures::stream::iter(frames).chain(futures::stream::unfold(body, |mut body| async move {
        body.frame().await.map(|frame| (frame, body))
    }));
    hyper::Request::from_parts(parts, StreamBody::new(replay).boxed_unsync())
}

#[cfg(test)]
mod tests;
