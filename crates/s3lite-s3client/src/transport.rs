//! The pluggable HTTP transport of a client (Go: `Options.Transport`, a `http.RoundTripper`).
//!
//! The client sends through reqwest. A custom `RoundTripper` is honoured by converting each built reqwest request into
//! an `http::Request` with a streamed body, handing it to the transport and turning the streamed `http::Response` back
//! into a `reqwest::Response`, so everything above `dispatch` (retry, error decoding, streaming bodies) is the same for
//! both stacks.
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use crate::prelude::*;
use http_body_util::BodyExt;
pub use s3lite_kernel::domain::kernel::roundtrip::RoundTripper;
use s3lite_kernel::domain::kernel::roundtrip::{emptyBody, fullBody, reqBody};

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
pub(super) async fn roundTrip(tr: &dyn RoundTripper, req: reqwest::Request) -> Result<reqwest::Response> {
    let resp = tr.RoundTripStreaming(toHttpRequest(req)?).await?;
    Ok(reqwest::Response::from(resp.map(|b| reqwest::Body::wrap_stream(b.into_data_stream()))))
}

fn toHttpRequest(req: reqwest::Request) -> Result<http::Request<reqBody>> {
    let (mut parts, body) = http::Request::<reqwest::Body>::try_from(req)?.into_parts();
    let body = match body.as_bytes() {
        // an empty buffer is no body at all: a stream of zero bytes would go out chunked
        Some(bytes) if bytes.is_empty() => emptyBody(),
        Some(bytes) => {
            // a known length avoids chunked transfer-encoding for the body
            parts.headers.entry(http::header::CONTENT_LENGTH).or_insert_with(|| http::HeaderValue::from(bytes.len()));
            fullBody(Bytes::copy_from_slice(bytes))
        }
        None => body.map_err(std::io::Error::other).boxed_unsync(),
    };
    Ok(http::Request::from_parts(parts, body))
}
