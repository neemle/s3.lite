//! The HTTP client transport every layer shares (Go: `http.RoundTripper`), over the `http` crate types.
//!
//! One method is required: [`RoundTripper::RoundTripStreaming`], request body and response body both streamed. The
//! buffered forms are defaults on top of it; a transport that wants to treat buffered exchanges specially (the gzip
//! decoding of the internode transport) overrides them.
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use anyhow::Result;
use async_trait::async_trait;
use bytes::Bytes;
use http_body_util::BodyExt;
use std::sync::Arc;

/// A request with its whole body in memory.
pub type HttpRequest = http::Request<Bytes>;
/// A response with its whole body in memory.
pub type HttpResponse = http::Response<Bytes>;
/// A streamed body: data frames or an I/O error.
pub type reqBody = http_body_util::combinators::UnsyncBoxBody<Bytes, std::io::Error>;

/// A body of one buffer (empty for an empty buffer).
pub fn fullBody(data: Bytes) -> reqBody {
    http_body_util::Full::new(data).map_err(|never| match never {}).boxed_unsync()
}

/// A body without data.
pub fn emptyBody() -> reqBody {
    http_body_util::Empty::<Bytes>::new().map_err(|never| match never {}).boxed_unsync()
}

/// Collects a streamed response into memory.
pub async fn collectResponse(resp: http::Response<reqBody>) -> Result<HttpResponse> {
    let (parts, body) = resp.into_parts();
    let data = body.collect().await.map_err(|e| anyhow::Error::new(e).context("net/http: read response body"))?;
    Ok(http::Response::from_parts(parts, data.to_bytes()))
}

/// http.RoundTripper: executes one HTTP transaction.
#[async_trait]
pub trait RoundTripper: Send + Sync {
    /// Streams the request body to the peer and the response body back to the caller.
    async fn RoundTripStreaming(&self, req: http::Request<reqBody>) -> Result<http::Response<reqBody>>;

    /// A request whose body is streamed (a body of unknown length such as the netperf reader never ends before
    /// the test is over); the response is buffered.
    async fn RoundTripStream(&self, req: http::Request<reqBody>) -> Result<HttpResponse> {
        collectResponse(self.RoundTripStreaming(req).await?).await
    }

    /// A buffered request and a buffered response.
    async fn RoundTrip(&self, req: HttpRequest) -> Result<HttpResponse> {
        let (parts, body) = req.into_parts();
        self.RoundTripStream(http::Request::from_parts(parts, fullBody(body))).await
    }
}

#[async_trait]
impl<T: RoundTripper + ?Sized> RoundTripper for Arc<T> {
    async fn RoundTripStreaming(&self, req: http::Request<reqBody>) -> Result<http::Response<reqBody>> {
        (**self).RoundTripStreaming(req).await
    }

    async fn RoundTripStream(&self, req: http::Request<reqBody>) -> Result<HttpResponse> {
        (**self).RoundTripStream(req).await
    }

    async fn RoundTrip(&self, req: HttpRequest) -> Result<HttpResponse> {
        (**self).RoundTrip(req).await
    }
}

/// The reqwest client as a transport (the impl lives here because of the orphan rule). A streamed request body goes
/// out chunked unless the request carries its Content-Length.
#[async_trait]
impl RoundTripper for reqwest::Client {
    async fn RoundTripStreaming(&self, req: http::Request<reqBody>) -> Result<http::Response<reqBody>> {
        let (parts, body) = req.into_parts();
        let body = reqwest::Body::wrap_stream(body.into_data_stream());
        let req = reqwest::Request::try_from(http::Request::from_parts(parts, body))?;
        let resp: http::Response<reqwest::Body> = self.execute(req).await?.into();
        Ok(resp.map(|b| b.map_err(std::io::Error::other).boxed_unsync()))
    }
}
