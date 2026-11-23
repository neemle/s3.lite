//! Surfaces: composition-level `axum::Router`s that the server hands requests to before the fallback service.
//!
//! A [`Surface`] (admin, STS, KMS, health, metrics, internode, ...) is an `axum::Router` plus the path prefixes it
//! claims. The server asks the surfaces in order; the first one whose prefix matches serves the request, every other
//! request goes to the fallback service. A surface can later move to its own listener: nothing in it depends on
//! the S3 listener except the [`ConnMeta`] request extension that carries the connection facts (peer address, TLS
//! state, connection context, protocol upgrade).
use anyhow::anyhow;
use crate::internal::http::headers;
use crate::internal::http::front::FrontService;
use crate::internal::http::server::{
    ConnInfo, GuardedBody, ReqGuard, RespBody, SharedIncoming, drain_request_body,
    http_err_server_closed, surface,
};
use crate::internal::http::server::upgrade::{UpgradeSlot, UpgradedConn};
use crate::prelude::Result;
use s3lite_ctx::Ctx;
use s3lite_tlskit::peer::TlsConnInfo;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};
use base64::Engine as _;
use http_body_util::BodyExt as _;
use crate::internal::handlers::SourceTrust;
use axum::body::Body;
use futures::TryStreamExt;
use http_body_util::BodyExt;
use tower::ServiceExt;

/// A condition on the request head, for a surface that shares its paths with another one.
pub type ClaimFn = Arc<dyn Fn(&hyper::Method, &hyper::Uri, &hyper::HeaderMap) -> bool + Send + Sync>;

/// One composed router and the paths it serves.
#[derive(Clone)]
pub struct Surface {
    pub name: &'static str,
    prefixes: Vec<&'static str>,
    filter: Option<ClaimFn>,
    router: axum::Router,
}

impl Surface {
    /// `prefixes` are matched with `starts_with` (put the trailing `/` into a prefix that names a directory).
    pub fn new(name: &'static str, prefixes: &[&'static str], router: axum::Router) -> Surface {
        Surface { name, prefixes: prefixes.to_vec(), filter: None, router }
    }

    /// A surface that serves the requests under the prefixes for which `filter` holds too.
    pub fn filtered(name: &'static str, prefixes: &[&'static str], filter: ClaimFn, router: axum::Router) -> Surface {
        Surface { name, prefixes: prefixes.to_vec(), filter: Some(filter), router }
    }

    pub fn claims(&self, method: &hyper::Method, uri: &hyper::Uri, headers: &hyper::HeaderMap) -> bool {
        self.prefixes.iter().any(|prefix| uri.path().starts_with(prefix)) && self.filter.as_ref().is_none_or(|f| f(method, uri, headers))
    }
}

/// The surface that serves `path`, if any.
pub(super) fn surface_for<'a>(surfaces: &'a [Surface], req: &hyper::Request<hyper::body::Incoming>) -> Option<&'a Surface> {
    surfaces.iter().find(|surface| surface.claims(req.method(), req.uri(), req.headers()))
}

/// Request extension of every request a surface serves: what the connection knows.
#[derive(Clone)]
pub struct ConnMeta {
    /// Peer address as `host:port`.
    pub remote: String,
    /// TLS state of the connection (None on plain HTTP).
    pub tls: Option<TlsConnInfo>,
    /// Ends when the client connection goes away (a taken-over connection: with that connection).
    pub conn_ctx: Ctx,
    /// Ends when the response is complete or dropped.
    pub req_ctx: Ctx,
    /// Which peers may tell the server where a request came from (see `Server::use_source_trust`).
    pub source_trust: Arc<SourceTrust>,
    upgrade: UpgradeSlot,
    h2: bool,
    error_log: Option<Arc<dyn Fn(&str) + Send + Sync>>,
}

impl ConnMeta {
    /// The facts of a request that did not come through the server loop (tests): no peer, no TLS.
    pub fn detached() -> ConnMeta {
        ConnMeta {
            remote: String::new(),
            tls: None,
            conn_ctx: Ctx::background(),
            req_ctx: Ctx::background(),
            source_trust: Arc::default(),
            upgrade: Arc::default(),
            h2: false,
            error_log: None,
        }
    }

    /// The facts of a request that arrived on the connection `ci`.
    pub(super) fn of(ci: &ConnInfo, req_ctx: Ctx) -> ConnMeta {
        ConnMeta {
            remote: ci.remote.clone(),
            tls: ci.tls.clone(),
            conn_ctx: ci.ctx.clone(),
            req_ctx,
            source_trust: ci.serve.source_trust.clone(),
            upgrade: ci.upgrade.clone(),
            h2: ci.h2,
            error_log: ci.serve.error_log.clone(),
        }
    }

    /// Reports a line to the server's error log (stderr when none is configured).
    pub fn log(&self, line: &str) {
        match &self.error_log {
            Some(log) => log(line),
            None => eprintln!("{line}"),
        }
    }

    /// Arms the protocol switch: the handler answers `101 Switching Protocols`; once the reply is out the returned
    /// receiver yields the raw connection. HTTP/2 connections cannot be switched.
    pub fn take_upgrade(&self) -> Result<tokio::sync::oneshot::Receiver<UpgradedConn>> {
        if self.h2 {
            return Err(anyhow!("http: HTTP/2 connections cannot be upgraded"));
        }
        let (sender, receiver) = tokio::sync::oneshot::channel();
        *self.upgrade.lock() = Some(sender);
        Ok(receiver)
    }
}

/// What is left to do once the response is done with: end the request context, give the request count back and
/// discard the unread rest of the request body, so the reply reaches a client that is still sending.
pub(super) struct ReqEnd {
    ctx: Ctx,
    drain: Option<SharedIncoming>,
    count: Option<Arc<AtomicI32>>,
    // an `Expect: 100-continue` request whose body nobody asked for stays unread: draining it would make hyper answer
    // 100 Continue after the final reply
    expect100: bool,
}

impl ReqEnd {
    /// The end of a request that never reached a handler (no context to end, nothing counted, nothing to drain).
    pub(super) fn idle() -> ReqEnd {
        ReqEnd { ctx: Ctx::background().child(), drain: None, count: None, expect100: false }
    }
}

impl Drop for ReqEnd {
    fn drop(&mut self) {
        self.ctx.cancel();
        if let Some(counter) = self.count.take() {
            counter.fetch_sub(1, Ordering::SeqCst);
        }
        if let Some(body) = self.drain.take()
            && (!self.expect100 || body.was_polled())
        {
            tokio::spawn(drain_request_body(body));
        }
    }
}

/// What `serve_surface` needs from the connection and the server.
pub(super) struct SurfaceCall {
    pub ci: Arc<ConnInfo>,
    pub surface: Surface,
    pub guard: ReqGuard,
    pub gate: Option<SurfaceGate>,
}

/// The shutdown flag and the in-flight counter of the server a surface request belongs to.
#[derive(Clone)]
pub struct SurfaceGate {
    pub in_shutdown: Arc<AtomicU32>,
    pub request_count: Arc<AtomicI32>,
}

pub(super) fn shutdown_reply(guard: ReqGuard) -> hyper::Response<GuardedBody> {
    let inner: RespBody = http_body_util::Full::new(bytes::Bytes::from(http_err_server_closed().to_string())).map_err(|never| match never {}).boxed_unsync();
    hyper::Response::builder()
        .status(hyper::StatusCode::SERVICE_UNAVAILABLE)
        .header(hyper::header::CONNECTION, "close")
        .header(hyper::header::RETRY_AFTER, "60")
        .body(GuardedBody { inner, _guard: guard, _end: Some(ReqEnd::idle()) })
        .expect("static response")
}

/// Counts a request in at the gate. False: the server is shutting down and the request is to be refused.
pub(super) fn enter_gate(gate: &Option<SurfaceGate>) -> bool {
    let Some(active_gate) = gate else { return true };
    if active_gate.in_shutdown.load(Ordering::SeqCst) != 0 {
        return false;
    }
    active_gate.request_count.fetch_add(1, Ordering::SeqCst);
    true
}

/// The request body for the service and the handle that drains what the service left unread. Dropping hyper's `Incoming`
/// with unread data makes hyper close the connection, which resets it while the client is still uploading. A request
/// without a body gets an empty one.
fn share_body(body: hyper::body::Incoming) -> (Body, Option<SharedIncoming>) {
    if hyper::body::Body::is_end_stream(&body) {
        return (Body::empty(), None);
    }
    let stream = body.into_data_stream().map_err(std::io::Error::other);
    let reader = tokio_util::io::StreamReader::new(Box::pin(stream));
    let shared = Arc::new(std::sync::Mutex::new(Box::pin(reader) as std::pin::Pin<Box<dyn tokio::io::AsyncRead + Send>>));
    let polled = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let drain = SharedIncoming(shared.clone(), polled.clone());
    (Body::from_stream(tokio_util::io::ReaderStream::new(SharedIncoming(shared, polled))), Some(drain))
}

/// A request that passed the gate: its parts (with the connection facts in the extensions), the shared body and what
/// is left to do at the end of the response.
pub(super) struct Admitted {
    pub request: hyper::Request<Body>,
    pub end: ReqEnd,
    /// Was the body read (by the service or the drain)? Shared with the body handle.
    pub polled: Arc<std::sync::atomic::AtomicBool>,
}

/// Wraps a request that passed the gate (see `enter_gate`) for a service: shared body, `ConnMeta` extension, the
/// end-of-request guard that gives the count back.
pub(super) fn admit(ci: &ConnInfo, gate: Option<SurfaceGate>, req: hyper::Request<hyper::body::Incoming>, expect100: bool) -> Admitted {
    let (mut parts, body) = req.into_parts();
    let (body, drain) = share_body(body);
    let polled = drain.as_ref().map(|drained| drained.1.clone()).unwrap_or_default();
    let req_ctx = ci.ctx.child();
    parts.extensions.insert(ConnMeta::of(ci, req_ctx.clone()));
    let end = ReqEnd { ctx: req_ctx, drain, count: gate.map(|gate| gate.request_count), expect100 };
    Admitted { request: hyper::Request::from_parts(parts, body), end, polled }
}

/// A request for the front service: the connection facts in its extensions and the end-of-request guard (the body stays
/// the one of hyper, the front service reads it itself).
pub(super) fn admit_front(
    ci: &ConnInfo,
    gate: Option<SurfaceGate>,
    mut req: hyper::Request<hyper::body::Incoming>,
) -> (hyper::Request<hyper::body::Incoming>, ReqEnd) {
    let req_ctx = ci.ctx.child();
    req.extensions_mut().insert(ConnMeta::of(ci, req_ctx.clone()));
    (req, ReqEnd { ctx: req_ctx, drain: None, count: gate.map(|gate| gate.request_count), expect100: false })
}

/// The answer of a service as a response the connection can send: the end of the request travels with its body.
pub(super) fn guarded(resp: hyper::Response<Body>, guard: ReqGuard, end: ReqEnd) -> hyper::Response<GuardedBody> {
    let (head, body) = resp.into_parts();
    let inner: RespBody = body.map_err(std::io::Error::other).boxed_unsync();
    hyper::Response::from_parts(head, GuardedBody { inner, _guard: guard, _end: Some(end) })
}

/// Serves one request on a surface.
pub(super) async fn serve_surface(call: SurfaceCall, req: hyper::Request<hyper::body::Incoming>) -> hyper::Response<GuardedBody> {
    let SurfaceCall { ci, surface, guard, gate } = call;
    if !enter_gate(&gate) {
        return shutdown_reply(guard);
    }
    let Admitted { request, end, .. } = admit(&ci, gate, req, false);
    let resp = match surface.router.oneshot(request).await {
        Ok(result) => result,
        Err(never) => match never {},
    };
    guarded(resp, guard, end)
}
