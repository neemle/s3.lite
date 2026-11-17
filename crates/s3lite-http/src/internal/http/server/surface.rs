//! Surfaces: composition-level `axum::Router`s that the server hands requests to before the net/http-style handler.
//!
//! A [`Surface`] (admin, STS, KMS, health, metrics, internode, ...) is an `axum::Router` plus the path prefixes it
//! claims. The server asks the surfaces in order; the first one whose prefix matches serves the request, every other
//! request goes to the legacy handler (S3). A surface can later move to its own listener: nothing in it depends on
//! the S3 listener except the [`ConnMeta`] request extension that carries the connection facts (peer address, TLS
//! state, connection context, protocol upgrade).
use super::*;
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
        self.prefixes.iter().any(|p| uri.path().starts_with(p)) && self.filter.as_ref().is_none_or(|f| f(method, uri, headers))
    }
}

/// The surface that serves `path`, if any.
pub(super) fn surface_for<'a>(surfaces: &'a [Surface], req: &hyper::Request<hyper::body::Incoming>) -> Option<&'a Surface> {
    surfaces.iter().find(|s| s.claims(req.method(), req.uri(), req.headers()))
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
    upgrade: Arc<parking_lot::Mutex<Option<tokio::sync::oneshot::Sender<nh::UpgradedConn>>>>,
    h2: bool,
}

impl ConnMeta {
    /// The facts of a request that did not come through the server loop (tests): no peer, no TLS.
    pub fn detached() -> ConnMeta {
        ConnMeta { remote: String::new(), tls: None, conn_ctx: Ctx::background(), req_ctx: Ctx::background(), upgrade: Arc::default(), h2: false }
    }

    pub(super) fn upgrade_slot(&self) -> Arc<parking_lot::Mutex<Option<tokio::sync::oneshot::Sender<nh::UpgradedConn>>>> {
        self.upgrade.clone()
    }

    pub(super) fn is_h2(&self) -> bool {
        self.h2
    }

    /// Arms the protocol switch: the handler answers `101 Switching Protocols`; once the reply is out the returned
    /// receiver yields the raw connection. HTTP/2 connections cannot be switched.
    pub fn take_upgrade(&self) -> Result<tokio::sync::oneshot::Receiver<nh::UpgradedConn>> {
        if self.h2 {
            return Err(anyhow!("http: HTTP/2 connections cannot be upgraded"));
        }
        let (tx, rx) = tokio::sync::oneshot::channel();
        *self.upgrade.lock() = Some(tx);
        Ok(rx)
    }
}

/// What is left to do once the response is done with: end the request context, give the request count back and
/// discard the unread rest of the request body, so the reply reaches a client that is still sending.
pub(super) struct ReqEnd {
    ctx: Ctx,
    drain: Option<sharedIncoming>,
    count: Option<Arc<AtomicI32>>,
}

impl Drop for ReqEnd {
    fn drop(&mut self) {
        self.ctx.cancel();
        if let Some(c) = self.count.take() {
            c.fetch_sub(1, Ordering::SeqCst);
        }
        if let Some(body) = self.drain.take() {
            tokio::spawn(drainRequestBody(body));
        }
    }
}

/// What `serve_surface` needs from the connection and the server.
pub(super) struct SurfaceCall {
    pub ci: Arc<connInfo>,
    pub surface: Surface,
    pub guard: reqGuard,
    pub gate: Option<SurfaceGate>,
}

/// The shutdown flag and the in-flight counter of the server a surface request belongs to.
#[derive(Clone)]
pub struct SurfaceGate {
    pub in_shutdown: Arc<AtomicU32>,
    pub request_count: Arc<AtomicI32>,
}

fn shutdown_reply(guard: reqGuard) -> hyper::Response<guardedBody> {
    let inner: respBody = http_body_util::Full::new(bytes::Bytes::from(http_ErrServerClosed().to_string())).map_err(|never| match never {}).boxed_unsync();
    let end = ReqEnd { ctx: Ctx::background().child(), drain: None, count: None };
    hyper::Response::builder()
        .status(hyper::StatusCode::SERVICE_UNAVAILABLE)
        .header(hyper::header::CONNECTION, "close")
        .header(hyper::header::RETRY_AFTER, "60")
        .body(guardedBody { inner, _guard: guard, _end: Some(end) })
        .expect("static response")
}

/// The request body for the router and the handle that drains what the router left unread. Dropping hyper's `Incoming` with
/// unread data makes hyper close the connection, which resets it while the client is still uploading.
fn share_body(body: hyper::body::Incoming) -> (Body, sharedIncoming) {
    let stream = body.into_data_stream().map_err(std::io::Error::other);
    let reader = tokio_util::io::StreamReader::new(Box::pin(stream));
    let shared = Arc::new(std::sync::Mutex::new(Box::pin(reader) as std::pin::Pin<Box<dyn tokio::io::AsyncRead + Send>>));
    let polled = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let drain = sharedIncoming(shared.clone(), polled.clone());
    (Body::from_stream(tokio_util::io::ReaderStream::new(sharedIncoming(shared, polled))), drain)
}

/// Serves one request on a surface.
pub(super) async fn serve_surface(call: SurfaceCall, req: hyper::Request<hyper::body::Incoming>) -> hyper::Response<guardedBody> {
    let SurfaceCall { ci, surface, guard, gate } = call;
    if let Some(g) = &gate {
        if g.in_shutdown.load(Ordering::SeqCst) != 0 {
            return shutdown_reply(guard);
        }
        g.request_count.fetch_add(1, Ordering::SeqCst);
    }
    let (mut parts, body) = req.into_parts();
    let (body, drain) = share_body(body);
    let req_ctx = ci.ctx.child();
    parts.extensions.insert(ConnMeta {
        remote: ci.remote.clone(),
        tls: ci.tls.clone(),
        conn_ctx: ci.ctx.clone(),
        req_ctx: req_ctx.clone(),
        upgrade: ci.upgrade.clone(),
        h2: ci.h2,
    });
    let end = ReqEnd { ctx: req_ctx, drain: Some(drain), count: gate.map(|g| g.request_count) };
    let resp = match surface.router.oneshot(hyper::Request::from_parts(parts, body)).await {
        Ok(r) => r,
        Err(never) => match never {},
    };
    let (head, body) = resp.into_parts();
    let inner: respBody = body.map_err(std::io::Error::other).boxed_unsync();
    hyper::Response::from_parts(head, guardedBody { inner, _guard: guard, _end: Some(end) })
}
