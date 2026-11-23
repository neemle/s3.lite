//! The fallback: the service that answers every request no surface claimed on a listener without a front service.
//!
//! It is a plain tower service (an `axum::Router` is one). The server owns what net/http did around a handler: the
//! `417` for an `Expect` header without `100-continue`, the `Connection: close` for a `100-continue` request whose
//! body nobody read, the `503` of a draining server, the in-flight counter and the recovery from a panic of the service
//! (logged, answered `500`; the server keeps serving).
use super::surface::{Admitted, admit, enter_gate, guarded, shutdown_reply};
use crate::internal::http::headers;
use crate::internal::http::server::{ConnInfo, GuardedBody, ReqGuard, RespBody};
use crate::internal::http::server::surface::{ConnMeta, SurfaceGate};
use crate::prelude::Error;
use std::sync::Arc;
use base64::Engine as _;
use http_body_util::BodyExt as _;
use axum::body::Body;
use futures::FutureExt;
use http_body_util::BodyExt;
use std::convert::Infallible;
use tower::ServiceExt;

/// The boxed fallback service.
pub type Fallback = tower::util::BoxCloneSyncService<hyper::Request<Body>, hyper::Response<Body>, Infallible>;

/// Boxes a tower service as the fallback.
pub fn box_fallback<S>(service: S) -> Fallback
where
    S: tower::Service<hyper::Request<Body>, Response = hyper::Response<Body>, Error = Infallible> + Clone + Send + Sync + 'static,
    S::Future: Send + 'static,
{
    tower::util::BoxCloneSyncService::new(service)
}

/// The fallback that answers `404 page not found` to every request (the reply of Go's `http.NotFoundHandler`).
pub fn not_found_fallback() -> axum::Router {
    axum::Router::new().fallback(|| async { text_reply(hyper::StatusCode::NOT_FOUND, "404 page not found") })
}

/// A plain-text error reply the way Go's `http.Error` writes it.
fn text_reply(status: hyper::StatusCode, message: &str) -> hyper::Response<Body> {
    hyper::Response::builder()
        .status(status)
        .header(hyper::header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .header("x-content-type-options", "nosniff")
        .body(Body::from(format!("{message}\n")))
        .expect("static response")
}

/// What the server needs from the connection to run the fallback for one request.
pub(super) struct FallbackCall {
    pub ci: Arc<ConnInfo>,
    pub service: Fallback,
    pub guard: ReqGuard,
    pub gate: Option<SurfaceGate>,
}

/// What a request says about `Expect` (HTTP/1 only: HTTP/2 has no `100-continue` hand-shake of its own here).
pub(super) struct Expectation {
    /// An `Expect` header without the `100-continue` token: refused with 417 before any service runs.
    pub unsupported: bool,
    /// An `Expect: 100-continue` request on HTTP/1.
    pub continue100: bool,
}

pub(super) fn expectation(req: &hyper::Request<hyper::body::Incoming>) -> Expectation {
    let h1 = req.version() != hyper::Version::HTTP_2;
    let expect = req.headers().get(hyper::header::EXPECT).map(|header_value| String::from_utf8_lossy(header_value.as_bytes()).into_owned()).unwrap_or_default();
    let has_token = expect.split(',').any(|token| token.trim().eq_ignore_ascii_case("100-continue"));
    Expectation { unsupported: h1 && !expect.is_empty() && !has_token, continue100: h1 && has_token }
}

/// Does the request say it has a body (a Content-Length other than 0, or a Transfer-Encoding)?
fn declares_body(headers: &hyper::HeaderMap) -> bool {
    let length = headers.get(hyper::header::CONTENT_LENGTH).and_then(|header_value| header_value.to_str().ok()).and_then(|header_value| header_value.parse::<i64>().ok());
    match length {
        Some(n) => n != 0,
        None => headers.contains_key(hyper::header::TRANSFER_ENCODING),
    }
}

pub(super) fn expectation_failed(guard: ReqGuard) -> hyper::Response<GuardedBody> {
    let inner: RespBody = http_body_util::Empty::<bytes::Bytes>::new().map_err(|never| match never {}).boxed_unsync();
    hyper::Response::builder()
        .status(hyper::StatusCode::EXPECTATION_FAILED)
        .header(hyper::header::CONNECTION, "close")
        .header(hyper::header::CONTENT_LENGTH, "0")
        .body(GuardedBody { inner, _guard: guard, _end: None })
        .expect("static response")
}

// panicMessage - the text of a panic payload (`panic!("..")` carries a &str or a String).
fn panic_message(rec: &(dyn std::any::Any + Send)) -> String {
    match (rec.downcast_ref::<&str>(), rec.downcast_ref::<String>()) {
        (Some(text), _) => text.to_string(),
        (_, Some(text)) => text.clone(),
        _ => "panic with a non-string payload".to_string(),
    }
}

/// What net/http does when a handler panics: the panic is logged and only this request ends, with a bare 500.
fn recovered(metadata: &ConnMeta, site: &str, rec: &(dyn std::any::Any + Send)) -> hyper::Response<Body> {
    metadata.log(&format!("http: panic serving {site}: {}", panic_message(rec)));
    text_reply(hyper::StatusCode::INTERNAL_SERVER_ERROR, "Internal Server Error")
}

/// Runs the service for one request; a panic of the call becomes a 500 reply.
async fn call_service(service: Fallback, request: hyper::Request<Body>) -> hyper::Response<Body> {
    let site = format!("{} {} {}", request.extensions().get::<ConnMeta>().map(|connection| connection.remote.as_str()).unwrap_or_default(), request.method(), request.uri());
    let metadata = request.extensions().get::<ConnMeta>().cloned().unwrap_or_else(ConnMeta::detached);
    match std::panic::AssertUnwindSafe(service.oneshot(request)).catch_unwind().await {
        Ok(Ok(resp)) => resp,
        Ok(Err(never)) => match never {},
        Err(rec) => recovered(&metadata, &site, rec.as_ref()),
    }
}

/// Serves one request with the fallback service.
pub(super) async fn serve_fallback(call: FallbackCall, req: hyper::Request<hyper::body::Incoming>) -> hyper::Response<GuardedBody> {
    let FallbackCall { ci, service, guard, gate } = call;
    let expect = expectation(&req);
    if expect.unsupported {
        return expectation_failed(guard);
    }
    if !enter_gate(&gate) {
        return shutdown_reply(guard);
    }
    let has_body = declares_body(req.headers());
    let Admitted { request, end, polled } = admit(&ci, gate, req, expect.continue100);
    let mut resp = call_service(service, request).await;
    // net/http: an "Expect: 100-continue" request whose body was never read (no 100 Continue was sent, so the client may
    // or may not send the body) is answered with "Connection: close"; otherwise the body bytes the client sends anyway
    // would be parsed as the next request on the connection.
    let switched = resp.status() == hyper::StatusCode::SWITCHING_PROTOCOLS;
    if expect.continue100 && !switched && has_body && !polled.load(std::sync::atomic::Ordering::SeqCst) {
        resp.headers_mut().insert(hyper::header::CONNECTION, hyper::header::HeaderValue::from_static("close"));
    }
    guarded(resp, guard, end)
}
