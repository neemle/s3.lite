//! The HTTP client transport every layer shares (Go: `http.RoundTripper`), over the `http` crate types.
//!
//! One method is required: [`RoundTripper::RoundTripStreaming`], request body and response body both streamed. The
//! buffered forms are defaults on top of it; a transport that wants to treat buffered exchanges specially (the gzip
//! decoding of the internode transport) overrides them.
#![warn(unused_must_use)]
use anyhow::Result;
use async_trait::async_trait;
use bytes::Bytes;
use http_body_util::BodyExt;
use std::sync::Arc;

#[cfg(test)]
mod tests;

/// A request with its whole body in memory.
pub type HttpRequest = http::Request<Bytes>;
/// A response with its whole body in memory.
pub type HttpResponse = http::Response<Bytes>;
/// A streamed body: data frames or an I/O error.
pub type ReqBody = http_body_util::combinators::UnsyncBoxBody<Bytes, std::io::Error>;

/// A body of one buffer (empty for an empty buffer).
pub fn full_body(data: Bytes) -> ReqBody {
    http_body_util::Full::new(data).map_err(|never| match never {}).boxed_unsync()
}

/// A body without data.
pub fn empty_body() -> ReqBody {
    http_body_util::Empty::<Bytes>::new().map_err(|never| match never {}).boxed_unsync()
}

/// A body streamed from an async reader (no length is known: the request goes out chunked unless it carries its own
/// Content-Length).
pub fn async_reader_body<R: tokio::io::AsyncRead + Send + 'static>(reader: R) -> ReqBody {
    reqwest::Body::wrap_stream(tokio_util::io::ReaderStream::new(reader)).map_err(std::io::Error::other).boxed_unsync()
}

/// A streamed body as an async reader of its data frames.
pub fn body_reader(body: ReqBody) -> std::pin::Pin<Box<dyn tokio::io::AsyncRead + Send>> {
    use futures::TryStreamExt;
    Box::pin(tokio_util::io::StreamReader::new(body.into_data_stream().map_err(std::io::Error::other)))
}

/// Collects a streamed response into memory.
pub async fn collect_response(resp: http::Response<ReqBody>) -> Result<HttpResponse> {
    let (parts, body) = resp.into_parts();
    let data = body.collect().await.map_err(|error| anyhow::Error::new(error).context("net/http: read response body"))?;
    Ok(http::Response::from_parts(parts, data.to_bytes()))
}

/// Sends a buffered request until `ctx` ends (Go: a request built with `NewRequestWithContext`).
pub async fn round_trip_ctx(tr: &dyn RoundTripper, ctx: &s3lite_ctx::Ctx, request: HttpRequest) -> Result<HttpResponse> {
    tokio::select! {
        response = tr.round_trip(request) => response,
        _ = ctx.cancelled() => Err(ctx.cause_err().unwrap_or(s3lite_ctx::CtxError::Canceled.into())),
    }
}

/// http.DefaultTransport: the transport of a caller that was given none (proxy from the environment).
pub static DEFAULT_TRANSPORT: std::sync::LazyLock<Arc<dyn RoundTripper>> =
    std::sync::LazyLock::new(|| Arc::new(reqwest::Client::new()));

/// http.RoundTripper: executes one HTTP transaction.
#[async_trait]
pub trait RoundTripper: Send + Sync {
    /// Streams the request body to the peer and the response body back to the caller.
    async fn round_trip_streaming(&self, req: http::Request<ReqBody>) -> Result<http::Response<ReqBody>>;

    /// A request whose body is streamed (a body of unknown length such as the netperf reader never ends before
    /// the test is over); the response is buffered.
    async fn round_trip_stream(&self, req: http::Request<ReqBody>) -> Result<HttpResponse> {
        collect_response(self.round_trip_streaming(req).await?).await
    }

    /// A buffered request and a buffered response.
    async fn round_trip(&self, req: HttpRequest) -> Result<HttpResponse> {
        let (parts, body) = req.into_parts();
        self.round_trip_stream(http::Request::from_parts(parts, full_body(body))).await
    }
}

#[async_trait]
impl<T: RoundTripper + ?Sized> RoundTripper for Arc<T> {
    async fn round_trip_streaming(&self, req: http::Request<ReqBody>) -> Result<http::Response<ReqBody>> {
        (**self).round_trip_streaming(req).await
    }

    async fn round_trip_stream(&self, req: http::Request<ReqBody>) -> Result<HttpResponse> {
        (**self).round_trip_stream(req).await
    }

    async fn round_trip(&self, request: HttpRequest) -> Result<HttpResponse> {
        (**self).round_trip(request).await
    }
}

/// The reqwest client as a transport (the impl lives here because of the orphan rule). A streamed request body goes
/// out chunked unless the request carries its Content-Length.
#[async_trait]
impl RoundTripper for reqwest::Client {
    async fn round_trip_streaming(&self, req: http::Request<ReqBody>) -> Result<http::Response<ReqBody>> {
        let req = reqwest_request(req)?;
        self.execute(req).await.map(streamed_reply).map_err(Into::into)
    }
}

fn reqwest_request(req: http::Request<ReqBody>) -> Result<reqwest::Request> {
    let (mut parts, body) = req.into_parts();
    let body = match http_body::Body::size_hint(&body).exact() {
        Some(0) => reqwest::Body::from(Bytes::new()),
        Some(n) => {
            parts.headers.entry(http::header::CONTENT_LENGTH).or_insert_with(|| http::HeaderValue::from(n));
            reqwest::Body::wrap_stream(body.into_data_stream())
        }
        None => reqwest::Body::wrap_stream(body.into_data_stream()),
    };
    Ok(reqwest::Request::try_from(http::Request::from_parts(parts, body))?)
}

fn streamed_reply(reply: reqwest::Response) -> http::Response<ReqBody> {
    let reply: http::Response<reqwest::Body> = reply.into();
    reply.map(|body| body.map_err(std::io::Error::other).boxed_unsync())
}
