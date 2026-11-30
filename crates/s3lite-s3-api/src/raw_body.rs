//! The body bytes of the bucket configuration requests that carry a digest (PutBucketLifecycleConfiguration,
//! PutBucketCors). s3s parses the XML into a DTO and drops the bytes; the digest is a statement about the bytes, so the
//! front reads a small, plain body first, parks it in the request extensions and replays it to s3s untouched.
use crate::cfg_digest::RawBody;
use crate::post_fields::ReplayBody;
use bytes::{Bytes, BytesMut};
use futures::StreamExt;
use http_body_util::{BodyExt, StreamBody};
use axum::body::Body;

/// A larger body is not captured (s3s refuses documents beyond its own limit anyway).
const LIMIT: u64 = 2 << 20;

/// A PUT of `?lifecycle` or `?cors` to a bucket with a plain body of a known, bounded size.
pub(crate) fn wants<B>(req: &hyper::Request<B>) -> bool {
    let sub = req
        .uri()
        .query()
        .unwrap_or("")
        .split('&')
        .map(|pair| pair.split('=').next().unwrap_or(""));
    let config = sub.into_iter().any(|k| k == "lifecycle" || k == "cors");
    config
        && req.method() == http::Method::PUT
        && plain(req.headers())
        && length(req.headers()).is_some_and(|n| n <= LIMIT)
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
