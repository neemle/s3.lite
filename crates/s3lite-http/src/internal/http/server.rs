//! PORT OF go-src/internal/http/server.go (265 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use futures::future::BoxFuture;
use futures::FutureExt;
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};
use tokio_util::sync::CancellationToken;

use crate::internal::deadlineconn;
use s3lite_ctx::Ctx;
use s3lite_tlskit::{ClientHelloInfo, ServerTlsConfig, TlsConnInfo};

mod fallback;
mod surface;
mod upgrade;
pub use fallback::{Fallback, NotFoundFallback, boxFallback};
pub use surface::{ClaimFn, ConnMeta, Surface, SurfaceGate};
pub use upgrade::{UpgradedConn, UpgradedIo};
use fallback::{FallbackCall, expectation, expectation_failed, serve_fallback};
use surface::{SurfaceCall, admit_front, enter_gate, serve_surface, shutdown_reply, surface_for};
use upgrade::{UpgradeSlot, upgradedIo};

// GlobalSrvVersion - is sent in the header to all http targets
pub static GlobalSrvVersion: parking_lot::RwLock<String> = parking_lot::RwLock::new(String::new());

// GlobalDeploymentID - is sent in the header to all http targets
pub static GlobalDeploymentID: parking_lot::RwLock<String> = parking_lot::RwLock::new(String::new());

// DefaultIdleTimeout for idle inactive connections
pub const DefaultIdleTimeout: Duration = Duration::from_secs(30);

// DefaultReadHeaderTimeout for very slow inactive connections
pub const DefaultReadHeaderTimeout: Duration = Duration::from_secs(30);

// DefaultMaxHeaderBytes - default maximum HTTP header size in bytes.
pub const DefaultMaxHeaderBytes: usize = 1 * 1024 * 1024; // 1 * humanize.MiByte

// ---- stand-ins for Go's net/http server types ----

// http_ErrServerClosed - stand-in for http.ErrServerClosed
pub fn http_ErrServerClosed() -> Error {
    anyhow!("http: Server closed")
}

// ConnState - stand-in for http.ConnState
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnState {
    StateNew,
    StateActive,
    StateIdle,
    StateHijacked,
    StateClosed,
}
pub use ConnState::*;

// ConnStateFn - func(conn net.Conn, state http.ConnState); conn is passed as `&dyn Any`
// so that callers can type-switch (e.g. *deadlineconn.DeadlineConn, *tls.Conn).
pub type ConnStateFn = Arc<dyn Fn(&dyn std::any::Any, ConnState) + Send + Sync>;

// HttpServer - stand-in for the embedded net/http.Server
#[derive(Clone, Default)]
pub struct HttpServer {
    // the service that answers what no surface claims when there is no front service (see `UseFallback`)
    pub Fallback: Option<Fallback>,
    pub TLSConfig: Option<ServerTlsConfig>,
    pub ConnState: Option<ConnStateFn>,
    pub IdleTimeout: Duration,
    pub ReadTimeout: Duration,
    pub ReadHeaderTimeout: Duration,
    pub WriteTimeout: Duration,
    pub MaxHeaderBytes: usize,
    pub BaseContext: Option<Arc<dyn Fn() -> CancellationToken + Send + Sync>>,
    pub ErrorLog: Option<Arc<dyn Fn(&str) + Send + Sync>>, // *log.Logger
    // axum routers served before the fallback (see surface.rs)
    pub Surfaces: Vec<Surface>,
    pub SurfaceGate: Option<SurfaceGate>,
    pub Front: Option<Arc<dyn FrontService>>,              // answers every request no surface claimed (the S3 listener)
}

// ---- Rust-only: the net/http server loop on top of hyper ----
//
// Mapping of http.Server:
//   TLSConfig          -> rustls (tlsconf::serverTls); certificates are resolved per connection through
//                         GetCertificate (SNI and local address), ALPN "h2" selects HTTP/2.
//   ReadHeaderTimeout  -> hyper's header_read_timeout (HTTP/1).
//   IdleTimeout, ReadTimeout, WriteTimeout -> the deadlines of the accepted connection (IdleConn): IdleTimeout is
//                         the absolute limit while waiting for a request, ReadTimeout / WriteTimeout the rolling
//                         limits of reads / writes while serving one (a transfer may outlast them while it makes
//                         progress, as the comment in Server.Init describes).
//   MaxHeaderBytes     -> hyper's HTTP/1 buffer limit.
//   ConnState          -> StateNew on accept, StateActive when a request is handed to a service (headers are read),
//                         StateIdle when its response is complete, StateClosed when the connection ends.
//   BaseContext        -> parent of the connection context; the request context is a child of the connection context
//                         and is canceled when the response is complete or the client connection goes away.
//   RemoteAddr / TLS   -> populated on every request.

struct serveCfg {
    fallback: Fallback,
    tls: Option<serverTls>,
    connState: Option<ConnStateFn>,
    idleTimeout: Duration,
    readTimeout: Duration,
    readHeaderTimeout: Duration,
    writeTimeout: Duration,
    maxHeaderBytes: usize,
    baseCtx: Ctx,
    errorLog: Option<Arc<dyn Fn(&str) + Send + Sync>>,
    surfaces: Vec<Surface>,
    gate: Option<SurfaceGate>,
    front: Option<Arc<dyn FrontService>>,
}

impl serveCfg {
    fn state(&self, conn: &dyn std::any::Any, state: ConnState) {
        if let Some(f) = &self.connState {
            f(conn, state);
        }
    }
}

impl HttpServer {
    // Serve accepts incoming connections on the Listener l.
    pub async fn Serve(&self, l: Arc<httpListener>, tlsConfig: Option<ServerTlsConfig>) -> Result<()> {
        let Some(fallback) = self.Fallback.clone() else {
            return Err(anyhow!("http: nil Handler"));
        };
        let cfg = Arc::new(serveCfg {
            fallback,
            tls: tlsConfig.as_ref().map(serverTls::new).transpose()?,
            connState: self.ConnState.clone(),
            idleTimeout: self.IdleTimeout,
            readTimeout: self.ReadTimeout,
            readHeaderTimeout: if self.ReadHeaderTimeout.is_zero() { self.ReadTimeout } else { self.ReadHeaderTimeout },
            writeTimeout: self.WriteTimeout,
            maxHeaderBytes: self.MaxHeaderBytes,
            baseCtx: match &self.BaseContext {
                Some(f) => Ctx::from(f()),
                None => Ctx::background(),
            },
            errorLog: self.ErrorLog.clone(),
            surfaces: self.Surfaces.clone(),
            gate: self.SurfaceGate.clone(),
            front: self.Front.clone(),
        });
        loop {
            let accepted = l.AcceptConn().await?;
            tokio::spawn(serveConn(cfg.clone(), accepted));
        }
    }
}

// serveConn - one accepted connection: TLS handshake, then HTTP/1 or HTTP/2 until the connection ends.
async fn serveConn(cfg: Arc<serveCfg>, accepted: AcceptedConn) {
    let AcceptedConn { conn, remote, local, idle } = accepted;
    idle.SetTimeouts(cfg.idleTimeout, cfg.readTimeout, cfg.writeTimeout);
    cfg.state(&idle, StateNew);
    let connCtx = cfg.baseCtx.child(); let cancelConn = connCtx.clone();
    // Go prints an IPv4-mapped peer address of a dual-stack listener as plain IPv4 (net.IP.String), not `[::ffff:a.b.c.d]`.
    let remoteAddr = remote
        .map(|a| match a {
            std::net::SocketAddr::V6(v6) => match v6.ip().to_ipv4_mapped() {
                Some(v4) => std::net::SocketAddr::new(std::net::IpAddr::V4(v4), v6.port()).to_string(),
                None => a.to_string(),
            },
            _ => a.to_string(),
        })
        .unwrap_or_default();

    // set by a handler that switched protocols (ConnMeta::take_upgrade): receives the connection once hyper let go of it
    let upgradeSlot: UpgradeSlot = Arc::new(parking_lot::Mutex::new(None));
    let upgradeSlotConn = upgradeSlot.clone();
    let cancelOnDrop = cancelConn.clone();
    let r: Result<bool> = async {
        let mut h2c = false;
        let (io, tlsState): (Conn, Option<TlsConnInfo>) = match &cfg.tls {
            None => {
                let (io, prior) = sniffH2c(conn).await?;
                h2c = prior;
                (io, None)
            }
            Some(t) => {
                let start = acceptTls(conn).await?;
                let sni = start.client_hello().server_name().unwrap_or("").to_string();
                let info = ClientHelloInfo { ServerName: sni.clone(), LocalAddr: local.map(|a| a.ip().to_string()).unwrap_or_default() };
                let stream = start.into_stream(t.configFor(&info)?).await?;
                let state = connectionState(stream.get_ref().1, &sni);
                (Box::new(stream) as Conn, Some(state))
            }
        };
        let h2 = h2c || tlsState.as_ref().map(|s| s.negotiated_protocol == "h2").unwrap_or(false);
        if h2 {
            // HTTP/2 owns its stream deadlines: do not pin the connection to the HTTP/1 absolute read deadline.
            idle.SetReadDeadlineStrict(false);
        }

        let tracker = Arc::new(activeTracker { n: std::sync::atomic::AtomicUsize::new(0), cfg: cfg.clone(), idle: idle.clone(), h2, tls: tlsState.clone() });
        let ci = Arc::new(connInfo { cfg: cfg.clone(), remote: remoteAddr.clone(), tls: tlsState, ctx: connCtx.clone(), tracker, upgrade: upgradeSlotConn, h2 });
        let svc = hyper::service::service_fn(move |req: hyper::Request<hyper::body::Incoming>| {
            let ci = ci.clone();
            async move { Ok::<_, std::convert::Infallible>(serve_one(ci, req).await) }
        });
        let io = hyper_util::rt::TokioIo::new(io);
        if h2 {
            hyper::server::conn::http2::Builder::new(hyper_util::rt::TokioExecutor::new()).timer(hyper_util::rt::TokioTimer::new()).serve_connection(io, svc).await?;
        } else {
            let mut b = hyper::server::conn::http1::Builder::new();
            b.timer(hyper_util::rt::TokioTimer::new());
            // net/http writes the canonical MIME header keys for the standard headers (Content-Type, X-Amz-Request-Id) but the
            // user metadata keys as stored (lower case); hyper lower-cases all of them. Title-casing them all would make
            // clients (botocore keeps the wire case in Metadata) return x-amz-meta-foo as 'Foo', so the lower-case form stays.
            if !cfg.readHeaderTimeout.is_zero() {
                b.header_read_timeout(cfg.readHeaderTimeout);
            }
            if cfg.maxHeaderBytes >= 8192 {
                b.max_buf_size(cfg.maxHeaderBytes);
            }
            // net/http closeWriteAndWait: when the server ends a connection (error replies to uploads whose body was not
            // read, Connection: close) it half-closes and keeps discarding what the client still sends, so the reply is
            // not destroyed by a TCP reset. hyper would drop the transport right away.
            let parts = b.serve_connection(io, svc).without_shutdown().await?;
            // A handler that answered 101 Switching Protocols takes the connection over (the grid websocket): no
            // deadlines apply to it any more (the new protocol manages its own), and it is not ours to close.
            let taken = upgradeSlot.lock().take();
            if let Some(tx) = taken {
                idle.ClearTimeouts();
                cfg.state(&idle, StateHijacked);
                let inner: Conn = parts.io.into_inner();
                let up = UpgradedConn { io: Box::new(upgradedIo { inner, cancel: Some(cancelOnDrop) }), buffered: parts.read_buf.to_vec() };
                if tx.send(up).is_err() {
                    // the handler is gone: nobody will close the connection
                    return Ok(false);
                }
                return Ok(true);
            }
            lingerClose(parts.io.into_inner()).await;
        }
        Ok(false)
    }
    .await;

    // the client connection is gone (or done): cancel everything still running on it. A connection that was taken
    // over lives on, its context ends with the connection (upgradedIo).
    let upgraded = matches!(r, Ok(true));
    if !upgraded {
        cancelConn.cancel();
    }
    let r = r.map(|_| ());
    if let Err(e) = r
        && let Some(log) = &cfg.errorLog {
            log(&format!("http: serve error from {}: {}", remoteAddr, e));
        }
    cfg.state(&idle, StateClosed);
}

// The preface a client opens an HTTP/2 connection with (RFC 9113 3.4).
const H2_PREFACE: &[u8; 24] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";

// sniffH2c - tells HTTP/2 with prior knowledge (h2c, what gRPC clients speak on a plain connection) from HTTP/1 on a plain
// connection: the first bytes are read until they differ from the preface (HTTP/1) or complete it (h2c). A short HTTP/1
// request is not waited for beyond its first differing byte. What was read is put back in front of the connection, both
// protocols read it again from the start.
async fn sniffH2c(mut conn: Conn) -> std::io::Result<(Conn, bool)> {
    use tokio::io::AsyncReadExt;
    let mut buf = [0u8; H2_PREFACE.len()];
    let mut have = 0;
    let h2c = loop {
        if buf[..have] != H2_PREFACE[..have] {
            break false;
        }
        if have == buf.len() {
            break true;
        }
        match conn.read(&mut buf[have..]).await? {
            0 => break false,
            n => have += n,
        }
    };
    Ok((Box::new(Rewind { head: buf[..have].to_vec(), at: 0, inner: conn }), h2c))
}

// Rewind - a connection with bytes that were read from it put back in front.
struct Rewind {
    head: Vec<u8>,
    at: usize,
    inner: Conn,
}

impl tokio::io::AsyncRead for Rewind {
    fn poll_read(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        if self.at < self.head.len() {
            let n = (self.head.len() - self.at).min(buf.remaining());
            buf.put_slice(&self.head[self.at..self.at + n]);
            self.at += n;
            return std::task::Poll::Ready(Ok(()));
        }
        std::pin::Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl tokio::io::AsyncWrite for Rewind {
    fn poll_write(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
        std::pin::Pin::new(&mut self.inner).poll_write(cx, buf)
    }
    fn poll_flush(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.inner).poll_flush(cx)
    }
    fn poll_shutdown(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.inner).poll_shutdown(cx)
    }
    fn poll_write_vectored(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, bufs: &[std::io::IoSlice<'_>]) -> std::task::Poll<std::io::Result<usize>> {
        std::pin::Pin::new(&mut self.inner).poll_write_vectored(cx, bufs)
    }
    fn is_write_vectored(&self) -> bool {
        self.inner.is_write_vectored()
    }
}

// lingerClose - shutdown(write), then discard incoming data until the peer closes (bounded).
async fn lingerClose(mut io: Conn) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        let _ = io.shutdown().await;
        let mut buf = vec![0u8; 16 << 10];
        loop {
            match io.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
        }
    })
    .await;
}

// activeTracker - turns request start / end on a connection into ConnState transitions.
struct activeTracker {
    n: std::sync::atomic::AtomicUsize,
    cfg: Arc<serveCfg>,
    idle: IdleHandle,
    h2: bool,
    tls: Option<TlsConnInfo>,
}

impl activeTracker {
    // the `net.Conn` handed to ConnState: the deadline handle, except on HTTP/2 where only the TLS state is offered
    fn notify(&self, state: ConnState) {
        match (&self.tls, self.h2) {
            (Some(t), true) => self.cfg.state(t, state),
            _ => self.cfg.state(&self.idle, state),
        }
    }
    fn begin(self: &Arc<Self>) -> reqGuard {
        if self.n.fetch_add(1, Ordering::SeqCst) == 0 {
            self.notify(StateActive);
        }
        reqGuard { t: self.clone() }
    }
}

// reqGuard - alive from the moment a request is handed to a service until its response is completely written.
struct reqGuard {
    t: Arc<activeTracker>,
}

impl Drop for reqGuard {
    fn drop(&mut self) {
        if self.t.n.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.t.notify(StateIdle);
        }
    }
}

struct connInfo {
    cfg: Arc<serveCfg>,
    remote: String,
    tls: Option<TlsConnInfo>,
    ctx: Ctx,
    tracker: Arc<activeTracker>,
    // receives the connection when a handler switched protocols, see ConnMeta::take_upgrade
    upgrade: UpgradeSlot,
    h2: bool,
}

type respBody = http_body_util::combinators::UnsyncBoxBody<bytes::Bytes, std::io::Error>;

// guardedBody - the response body; completing (or dropping) it ends the request for ConnState purposes.
struct guardedBody {
    inner: respBody,
    _guard: reqGuard,
    _end: Option<surface::ReqEnd>,
}

impl hyper::body::Body for guardedBody {
    type Data = bytes::Bytes;
    type Error = std::io::Error;
    fn poll_frame(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<Option<std::result::Result<hyper::body::Frame<bytes::Bytes>, std::io::Error>>> {
        std::pin::Pin::new(&mut self.inner).poll_frame(cx)
    }
    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }
    fn size_hint(&self) -> hyper::body::SizeHint {
        self.inner.size_hint()
    }
}

// sharedIncoming - AsyncRead handle on the request body stream; every clone reads the same stream.
struct sharedIncoming(std::sync::Arc<std::sync::Mutex<std::pin::Pin<Box<dyn tokio::io::AsyncRead + Send>>>>, std::sync::Arc<std::sync::atomic::AtomicBool>);

impl sharedIncoming {
    // was_polled - did anybody read from the body stream (the service, or the drain)?
    fn was_polled(&self) -> bool {
        self.1.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl tokio::io::AsyncRead for sharedIncoming {
    fn poll_read(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        self.1.store(true, std::sync::atomic::Ordering::SeqCst);
        let mut g = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        g.as_mut().poll_read(cx, buf)
    }
}

// drainRequestBody discards the unread part of a request body (up to maxDrainBytes / maxDrainTime).
async fn drainRequestBody(mut body: sharedIncoming) {
    use tokio::io::AsyncReadExt;
    const maxDrainBytes: u64 = 256 << 20;
    const maxDrainTime: std::time::Duration = std::time::Duration::from_secs(30);
    let _ = tokio::time::timeout(maxDrainTime, async {
        let mut buf = vec![0u8; 64 << 10];
        let mut total: u64 = 0;
        loop {
            match body.read(&mut buf).await {
                Ok(0) | Err(_) => return,
                Ok(n) => {
                    total += n as u64;
                    if total >= maxDrainBytes {
                        return;
                    }
                }
            }
        }
    })
    .await;
}

/// Runs a front service call on a task of its own: hyper polls the service future inside the task of the connection, and
/// a service that reads its body with a blocking adapter would stall the very task that has to read the socket (and to
/// answer `Expect: 100-continue`). A panic of the call becomes a 500 reply.
async fn serve_front(call: futures::future::BoxFuture<'static, hyper::Response<FrontBody>>) -> hyper::Response<FrontBody> {
    use http_body_util::BodyExt;
    match tokio::spawn(call).await {
        Ok(resp) => resp,
        Err(_) => {
            let body = http_body_util::Full::new(bytes::Bytes::new()).map_err(|never| match never {});
            let mut resp = hyper::Response::new(body.boxed_unsync());
            *resp.status_mut() = hyper::StatusCode::INTERNAL_SERVER_ERROR;
            resp
        }
    }
}

/// Serves one request with the front service: the gate of the server (in-flight count, refusal while it shuts down) and the
/// `Expect` check are the ones the fallback has, the request carries the facts of its connection (`ConnMeta`).
async fn serve_by_front(
    ci: &connInfo,
    front: Arc<dyn FrontService>,
    guard: reqGuard,
    req: hyper::Request<hyper::body::Incoming>,
) -> hyper::Response<guardedBody> {
    if expectation(&req).unsupported {
        return expectation_failed(guard);
    }
    let gate = ci.cfg.gate.clone();
    if !enter_gate(&gate) {
        return shutdown_reply(guard);
    }
    let (req, end) = admit_front(ci, gate, req);
    let (head, inner) = serve_front(front.serve(req)).await.into_parts();
    hyper::Response::from_parts(head, guardedBody { inner, _guard: guard, _end: Some(end) })
}

async fn serve_one(ci: Arc<connInfo>, req: hyper::Request<hyper::body::Incoming>) -> hyper::Response<guardedBody> {
    let guard = ci.tracker.begin();
    if let Some(surface) = surface_for(&ci.cfg.surfaces, &req).cloned() {
        let gate = ci.cfg.gate.clone();
        return serve_surface(SurfaceCall { ci, surface, guard, gate }, req).await;
    }
    if let Some(front) = ci.cfg.front.clone() {
        return serve_by_front(&ci, front, guard, req).await;
    }
    let service = ci.cfg.fallback.clone();
    let gate = ci.cfg.gate.clone();
    serve_fallback(FallbackCall { ci, service, guard, gate }, req).await
}

// ServeFn - the `serve func() error` returned by Server.Init
pub type ServeFn = Box<dyn FnOnce() -> BoxFuture<'static, Result<()>> + Send>;

// Server - extended http.Server supports multiple addresses to serve and enhanced connection handling.
pub struct Server {
    pub http_Server: parking_lot::Mutex<HttpServer>,                     // embedded http.Server (Init replaces ConnState through &self)
    pub Addrs: Vec<String>,                                              // addresses on which the server listens for new connection.
    pub TCPOptions: TCPOptions,                                          // all the configurable TCP conn specific configurable options.
    pub listenerMutex: parking_lot::Mutex<()>,                           // to guard 'listener' field.
    pub listener: parking_lot::Mutex<Option<Arc<httpListener>>>,         // HTTP listener for all 'Addrs' field.
    pub inShutdown: Arc<AtomicU32>,                                      // indicates whether the server is in shutdown or not
    pub requestCount: Arc<AtomicI32>,                                    // counter holds no. of request in progress.
}

impl Server {
    // GetRequestCount - returns number of request in progress.
    pub fn GetRequestCount(&self) -> i32 {
        self.requestCount.load(Ordering::SeqCst)
    }

    // Init - init HTTP server
    pub async fn Init(&self, listenCtx: &Ctx, listenErrCallback: impl Fn(&str, &Error)) -> Result<ServeFn> {
        let listenCtx: tokio_util::sync::CancellationToken = listenCtx.to_token();
        // Take a copy of server fields.
        let (tlsConfig, connState): (Option<ServerTlsConfig>, Option<ConnStateFn>) = {
            let g = self.http_Server.lock();
            (g.TLSConfig.clone(), g.ConnState.clone())
        };

        // Create new HTTP listener.
        let (listener, listenErrs) = newHTTPListener(listenCtx, &self.Addrs, self.TCPOptions.clone()).await;

        let mut interfaceFound = false;
        for i in 0..listenErrs.len() {
            if let Some(e) = &listenErrs[i] {
                listenErrCallback(&self.Addrs[i], e);
            } else {
                interfaceFound = true;
            }
        }
        if !interfaceFound {
            return Err(anyhow!("no available interface found"));
        }
        let listener = listener.unwrap();

        // The gate of the surfaces and the fallback: 503 (service unavailable) while the server is in shutdown, and the count
        // of the requests in flight.
        {
            let _g = self.listenerMutex.lock();
            let mut g = self.http_Server.lock();
            g.SurfaceGate = Some(SurfaceGate { in_shutdown: self.inShutdown.clone(), request_count: self.requestCount.clone() });
            *self.listener.lock() = Some(listener.clone());
        }

        self.http_Server.lock().ConnState = Some(Arc::new(move |conn: &dyn std::any::Any, state: ConnState| {
            // Go: a *tls.Conn that negotiated h2 owns its stream deadlines (raw = nil), otherwise the TLS layer's
            // underlying conn is the DeadlineConn. Serve hands HTTP/2 connections' callbacks the TLS state instead of
            // the deadline handle, so only HTTP/1 (plain or TLS) connections reach the downcast below.
            let raw: Option<&dyn std::any::Any> = Some(conn);
            if let Some(raw) = raw
                && let Some(dc) = raw.downcast_ref::<IdleHandle>() {
                    match state {
                        StateNew | StateIdle => {
                            dc.SetReadDeadlineStrict(true);
                        }
                        StateActive => {
                            // net/http has finished reading the headers, including buffered
                            // requests. Keep ReadTimeout as a rolling idle limit for uploads.
                            dc.SetReadDeadlineStrict(false);
                        }
                        _ => {}
                    }
                }
            if let Some(connState) = &connState {
                connState(conn, state);
            }
        }));

        // var l net.Listener = listener
        // if tlsConfig != nil { l = tls.NewListener(listener, tlsConfig) }
        // (TLS wrapping is performed inside HttpServer::Serve, TODO(port))

        let httpServer = self.http_Server.lock().clone();
        let serve: ServeFn = Box::new(move || async move { httpServer.Serve(listener, tlsConfig).await }.boxed());

        Ok(serve)
    }

    // Shutdown - shuts down HTTP server.
    pub fn Shutdown(&self) -> Result<()> {
        let g = self.listenerMutex.lock();
        if self.listener.lock().is_none() {
            drop(g);
            return Err(http_ErrServerClosed());
        }
        drop(g);

        if self.inShutdown.fetch_add(1, Ordering::SeqCst) + 1 > 1 {
            // shutdown in progress
            return Err(http_ErrServerClosed());
        }

        // Close underneath HTTP listener.
        let g = self.listenerMutex.lock();
        let err = self.listener.lock().as_ref().unwrap().Close();
        drop(g);
        err?;

        // Wait for opened connection to be closed up to Shutdown timeout.
        Ok(())
    }

    // UseIdleTimeout configure idle connection timeout
    pub fn UseIdleTimeout(&mut self, d: Duration) -> &mut Server {
        self.http_Server.get_mut().IdleTimeout = d;
        self
    }

    // UseReadTimeout configure connection request read timeout.
    pub fn UseReadTimeout(&mut self, d: Duration) -> &mut Server {
        self.http_Server.get_mut().ReadTimeout = d;
        self
    }

    // UseReadHeaderTimeout configure read header timeout
    pub fn UseReadHeaderTimeout(&mut self, d: Duration) -> &mut Server {
        self.http_Server.get_mut().ReadHeaderTimeout = d;
        self
    }

    // UseWriteTimeout configure connection response write timeout.
    pub fn UseWriteTimeout(&mut self, d: Duration) -> &mut Server {
        self.http_Server.get_mut().WriteTimeout = d;
        self
    }

    // UseFallback configures the service that answers what no surface claims when no front service is installed (an `axum::Router` is one)
    pub fn UseFallback<S>(&mut self, service: S) -> &mut Server
    where
        S: tower::Service<hyper::Request<axum::body::Body>, Response = hyper::Response<axum::body::Body>, Error = std::convert::Infallible>
            + Clone
            + Send
            + Sync
            + 'static,
        S::Future: Send + 'static,
    {
        self.http_Server.get_mut().Fallback = Some(boxFallback(service));
        self
    }

    // UseSurfaces configures the axum routers that serve their paths before the fallback
    pub fn UseSurfaces(&mut self, surfaces: Vec<Surface>) -> &mut Server {
        self.http_Server.get_mut().Surfaces = surfaces;
        self
    }

    // UseFrontService installs the service that answers every request no surface claims (the fallback is not asked then)
    pub fn UseFrontService(&mut self, f: Arc<dyn FrontService>) -> &mut Server {
        self.http_Server.get_mut().Front = Some(f);
        self
    }

    // UseTLSConfig pass configured TLSConfig for this HTTP *Server
    pub fn UseTLSConfig(&mut self, cfg: Option<ServerTlsConfig>) -> &mut Server {
        self.http_Server.get_mut().TLSConfig = cfg;
        self
    }

    // UseBaseContext use custom base context for this HTTP *Server
    pub fn UseBaseContext(&mut self, ctx: &Ctx) -> &mut Server {
        let ctx: tokio_util::sync::CancellationToken = ctx.to_token();
        self.http_Server.get_mut().BaseContext = Some(Arc::new(move || ctx.clone()));
        self
    }

    // UseCustomLogger use customized logger for this HTTP *Server
    pub fn UseCustomLogger(&mut self, l: Arc<dyn Fn(&str) + Send + Sync>) -> &mut Server {
        self.http_Server.get_mut().ErrorLog = Some(l);
        self
    }

    // UseTCPOptions use custom TCP options on raw socket
    pub fn UseTCPOptions(&mut self, opts: TCPOptions) -> &mut Server {
        self.TCPOptions = opts;
        self
    }
}

// NewServer - creates new HTTP server using given arguments.
pub fn NewServer(addrs: Vec<String>) -> Server {
    let mut httpServer = Server {
        http_Server: parking_lot::Mutex::new(HttpServer::default()),
        Addrs: addrs,
        TCPOptions: TCPOptions::default(),
        listenerMutex: parking_lot::Mutex::new(()),
        listener: parking_lot::Mutex::new(None),
        inShutdown: Arc::new(AtomicU32::new(0)),
        requestCount: Arc::new(AtomicI32::new(0)),
    };
    // This is not configurable for now.
    httpServer.http_Server.get_mut().MaxHeaderBytes = DefaultMaxHeaderBytes;
    httpServer
}

// SetSrvVersion -- s3.lite version from the main package is set here
pub fn SetSrvVersion(version: &str) {
    *GlobalSrvVersion.write() = version.to_string();
}

// SetDeploymentID -- Deployment Id from the main package is set here
pub fn SetDeploymentID(deploymentID: &str) {
    *GlobalDeploymentID.write() = deploymentID.to_string();
}
