//! The pluggable HTTP transport of a client (Go: `Options.Transport`, a `http.RoundTripper`).
//!
//! The client sends through reqwest. A custom `RoundTripper` is honoured by converting each built reqwest request into
//! an `http::Request` with a streamed body, handing it to the transport and turning the streamed `http::Response` back
//! into a `reqwest::Response`, so everything above `dispatch` (retry, error decoding, streaming bodies) is the same for
//! both stacks.
#![warn(unused_must_use)]
use anyhow::anyhow;
use bytes::Bytes;
use crate::prelude::Result;
use std::sync::Arc;
use base64::Engine as _;
use http_body_util::BodyExt;
pub use s3lite_kernel::domain::kernel::roundtrip::RoundTripper;
use s3lite_kernel::domain::kernel::roundtrip::{empty_body, full_body, ReqBody};

/// What `Options<T>::Transport` may be: nothing (`()`, the default reqwest stack), or any way of naming a `RoundTripper`.
pub trait IntoClientTransport {
    fn into_client_transport(self) -> Option<Arc<dyn RoundTripper>>;
}

impl IntoClientTransport for () {
    fn into_client_transport(self) -> Option<Arc<dyn RoundTripper>> {
        None
    }
}

impl IntoClientTransport for Arc<dyn RoundTripper> {
    fn into_client_transport(self) -> Option<Arc<dyn RoundTripper>> {
        Some(self)
    }
}

impl IntoClientTransport for Option<Arc<dyn RoundTripper>> {
    fn into_client_transport(self) -> Option<Arc<dyn RoundTripper>> {
        self
    }
}

impl IntoClientTransport for reqwest::Client {
    fn into_client_transport(self) -> Option<Arc<dyn RoundTripper>> {
        Some(Arc::new(self))
    }
}

/// The transport a client was given, kept in the transport-erased options (`Debug`/`Clone`/`Default` for the options).
#[derive(Clone, Default)]
pub struct TransportHandle(pub Option<Arc<dyn RoundTripper>>);

impl std::fmt::Debug for TransportHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_some() { "TransportHandle(custom)" } else { "TransportHandle(default)" })
    }
}

/// Sends `req` through `tr`: reqwest request in, reqwest response out.
pub(super) async fn perform_round_trip(tr: &dyn RoundTripper, req: reqwest::Request) -> Result<reqwest::Response> {
    use futures::TryFutureExt;
    futures::future::ready(to_http_request(req))
        .and_then(|request| tr.round_trip_streaming(request))
        .await
        .map(|resp| reqwest::Response::from(resp.map(|chunk| reqwest::Body::wrap_stream(chunk.into_data_stream()))))
}

fn to_http_request(req: reqwest::Request) -> Result<http::Request<ReqBody>> {
    http::Request::<reqwest::Body>::try_from(req).map_err(anyhow::Error::new).map(streamed_request)
}

/// The request with the body of a streaming transport: empty, a buffer of known length or the stream itself.
fn streamed_request(request: http::Request<reqwest::Body>) -> http::Request<ReqBody> {
    let (mut parts, body) = request.into_parts();
    let body = match body.as_bytes() {
        // an empty buffer is no body at all: a stream of zero bytes would go out chunked
        Some(bytes) if bytes.is_empty() => empty_body(),
        Some(bytes) => {
            // a known length avoids chunked transfer-encoding for the body
            parts.headers.entry(http::header::CONTENT_LENGTH).or_insert_with(|| http::HeaderValue::from(bytes.len()));
            full_body(Bytes::copy_from_slice(bytes))
        }
        None => body.map_err(std::io::Error::other).boxed_unsync(),
    };
    http::Request::from_parts(parts, body)
}
