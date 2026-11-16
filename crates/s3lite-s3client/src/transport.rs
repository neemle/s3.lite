//! The pluggable HTTP transport of a client (Go: `Options.Transport`, a `http.RoundTripper`).
//!
//! The client sends through reqwest. A custom `RoundTripper` is honoured by converting each built reqwest request into the
//! `net/http` shim request, handing it to the transport and turning the shim response back into a `reqwest::Response`, so
//! everything above `dispatch` (retry, error decoding, streaming bodies) is the same for both stacks.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use crate::vendor::net_http as http;
use futures::TryStreamExt;

/// What `Options<T>::Transport` may be: nothing (`()`, the default reqwest stack), or any way of naming a `RoundTripper`.
pub trait IntoClientTransport {
    fn into_client_transport(self) -> Option<Arc<dyn http::RoundTripper>>;
}

impl IntoClientTransport for () {
    fn into_client_transport(self) -> Option<Arc<dyn http::RoundTripper>> {
        None
    }
}

impl IntoClientTransport for Arc<dyn http::RoundTripper> {
    fn into_client_transport(self) -> Option<Arc<dyn http::RoundTripper>> {
        Some(self)
    }
}

impl IntoClientTransport for Option<Arc<dyn http::RoundTripper>> {
    fn into_client_transport(self) -> Option<Arc<dyn http::RoundTripper>> {
        self
    }
}

impl IntoClientTransport for Option<Arc<http::Transport>> {
    fn into_client_transport(self) -> Option<Arc<dyn http::RoundTripper>> {
        self.map(|t| t as Arc<dyn http::RoundTripper>)
    }
}

impl IntoClientTransport for reqwest::Client {
    fn into_client_transport(self) -> Option<Arc<dyn http::RoundTripper>> {
        Some(http::RoundTripper_from(self))
    }
}

/// The transport a client was given, kept in the transport-erased options (`Debug`/`Clone`/`Default` for the options).
#[derive(Clone, Default)]
pub struct TransportHandle(pub Option<Arc<dyn http::RoundTripper>>);

impl std::fmt::Debug for TransportHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_some() { "TransportHandle(custom)" } else { "TransportHandle(default)" })
    }
}

/// Sends `req` through `tr`: reqwest request in, reqwest response out.
pub(super) async fn roundTrip(tr: &dyn http::RoundTripper, mut req: reqwest::Request) -> Result<reqwest::Response> {
    let shim = toShimRequest(&mut req)?;
    let resp = tr.RoundTrip(shim).await?;
    fromShimResponse(resp)
}

fn toShimRequest(req: &mut reqwest::Request) -> Result<http::Request> {
    let mut hdr = http::Header::new();
    for (k, v) in req.headers().iter() {
        hdr.Add(k.as_str(), String::from_utf8_lossy(v.as_bytes()).to_string());
    }
    let (body, len) = match req.body_mut().take() {
        None => (http::Body::nil(), 0),
        Some(b) => match b.as_bytes() {
            // an empty buffer is no body at all: a stream of zero bytes would go out chunked
            Some(bytes) if bytes.is_empty() => (http::Body::nil(), 0),
            Some(bytes) => (http::Body::from_bytes(bytes.to_vec()), bytes.len() as i64),
            None => (streamBody(b), declaredLength(&hdr)),
        },
    };
    let mut out = http::NewRequest(req.method().as_str(), req.url().as_str(), None::<Box<dyn std::io::Read + Send>>)?;
    out.Header = hdr;
    out.Body = body;
    out.ContentLength = len;
    Ok(out)
}

fn declaredLength(h: &http::Header) -> i64 {
    h.Get("Content-Length").parse().unwrap_or(-1)
}

fn streamBody(b: reqwest::Body) -> http::Body {
    let stream = http_body_util::BodyExt::into_data_stream(b).map_err(std::io::Error::other);
    http::Body::from_async_reader(tokio_util::io::StreamReader::new(stream))
}

fn fromShimResponse(resp: http::Response) -> Result<reqwest::Response> {
    let mut b = ::http::Response::builder().status(u16::try_from(resp.StatusCode)?);
    for (k, vs) in resp.Header.iter() {
        for v in vs {
            b = b.header(k.as_str(), v.as_str());
        }
    }
    let stream = tokio_util::io::ReaderStream::new(resp.Body);
    Ok(reqwest::Response::from(b.body(reqwest::Body::wrap_stream(stream))?))
}
