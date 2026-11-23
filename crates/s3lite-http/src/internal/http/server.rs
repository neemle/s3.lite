//! PORT OF go-src/internal/http/server.go (265 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::internal::http::{front, listener};
use crate::internal::http::dial_dnscache::Conn;
use crate::internal::http::front::{FrontBody, FrontService};
use crate::internal::http::listener::{AcceptedConn, HttpListener, IdleHandle, TCPOptions, new_http_listener};
use crate::internal::http::server::ConnState::{StateActive, StateClosed, StateHijacked, StateIdle, StateNew};
use crate::internal::http::tlsconf::{ServerTls, connection_state};
use crate::internal::http::tlsverify::accept_tls;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::time::Duration;
use base64::Engine as _;
use http_body_util::BodyExt as _;
use futures::future::BoxFuture;
use futures::FutureExt;
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};
use tokio_util::sync::CancellationToken;

use crate::internal::handlers::SourceTrust;
use s3lite_ctx::Ctx;
use s3lite_tlskit::{ClientHelloInfo, ServerTlsConfig, TlsConnInfo};

mod fallback;
mod surface;
mod upgrade;
pub use fallback::{Fallback, not_found_fallback, box_fallback};
pub use surface::{ClaimFn, ConnMeta, Surface, SurfaceGate};
pub use upgrade::{UpgradedConn, UpgradedIo};
use fallback::{FallbackCall, expectation, expectation_failed, serve_fallback};
use surface::{SurfaceCall, admit_front, enter_gate, serve_surface, shutdown_reply, surface_for};
use upgrade::{UpgradeSlot, UpgradedIoAdapter};

// DefaultIdleTimeout for idle inactive connections
pub const DEFAULT_IDLE_TIMEOUT: Duration = Duration::from_secs(30);

// DefaultReadHeaderTimeout for very slow inactive connections
pub const DEFAULT_READ_HEADER_TIMEOUT: Duration = Duration::from_secs(30);

// DefaultMaxHeaderBytes - default maximum HTTP header size in bytes.
pub const DEFAULT_MAX_HEADER_BYTES: usize = 1 * 1024 * 1024; // 1 * humanize.MiByte

// ---- stand-ins for Go's net/http server types ----

// http_ErrServerClosed - stand-in for http.ErrServerClosed
pub(crate) fn http_err_server_closed() -> Error {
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
pub(crate) type ConnStateFn = Arc<dyn Fn(&dyn std::any::Any, ConnState) + Send + Sync>;

// HttpServer - stand-in for the embedded net/http.Server
#[derive(Clone, Default)]
pub struct HttpServer {
    // the service that answers what no surface claims when there is no front service (see `UseFallback`)
    pub fallback: Option<Fallback>,
    pub tls_config: Option<ServerTlsConfig>,
    pub conn_state: Option<ConnStateFn>,
    pub idle_timeout: Duration,
    pub read_timeout: Duration,
    pub read_header_timeout: Duration,
    pub write_timeout: Duration,
    pub max_header_bytes: usize,
    pub base_context: Option<Arc<dyn Fn() -> CancellationToken + Send + Sync>>,
    pub error_log: Option<Arc<dyn Fn(&str) + Send + Sync>>, // *log.Logger
    // axum routers served before the fallback (see surface.rs)
    pub surfaces: Vec<Surface>,
    pub surface_gate: Option<SurfaceGate>,
    pub front: Option<Arc<dyn FrontService>>,              // answers every request no surface claimed (the S3 listener)
    pub source_trust: Arc<SourceTrust>,                    // which peers may tell the server where a request came from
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

struct ServeCfg {
    fallback: Fallback,
    tls: Option<ServerTls>,
    conn_state: Option<ConnStateFn>,
    idle_timeout: Duration,
    read_timeout: Duration,
    read_header_timeout: Duration,
    write_timeout: Duration,
    max_header_bytes: usize,
    base_ctx: Ctx,
    error_log: Option<Arc<dyn Fn(&str) + Send + Sync>>,
    surfaces: Vec<Surface>,
    gate: Option<SurfaceGate>,
    front: Option<Arc<dyn FrontService>>,
    source_trust: Arc<SourceTrust>,
}

impl ServeCfg {
    fn state(&self, connection: &dyn std::any::Any, state: ConnState) {
        if let Some(f) = &self.conn_state {
            f(connection, state);
        }
    }
}

impl HttpServer {
    // Serve accepts incoming connections on the Listener l.
    pub(crate) async fn serve(&self, listener: Arc<HttpListener>, tls_config: Option<ServerTlsConfig>) -> Result<()> {
        let Some(fallback) = self.fallback.clone() else {
            return Err(anyhow!("http: nil Handler"));
        };
        let config = Arc::new(ServeCfg {
            fallback,
            tls: tls_config.as_ref().map(ServerTls::new).transpose()?,
            conn_state: self.conn_state.clone(),
            idle_timeout: self.idle_timeout,
            read_timeout: self.read_timeout,
            read_header_timeout: if self.read_header_timeout.is_zero() { self.read_timeout } else { self.read_header_timeout },
            write_timeout: self.write_timeout,
            max_header_bytes: self.max_header_bytes,
            base_ctx: match &self.base_context {
                Some(f) => Ctx::from(f()),
                None => Ctx::background(),
            },
            error_log: self.error_log.clone(),
            surfaces: self.surfaces.clone(),
            gate: self.surface_gate.clone(),
            front: self.front.clone(),
            source_trust: self.source_trust.clone(),
        });
        loop {
            let accepted = listener.accept_conn().await?;
            tokio::spawn(serve_conn(config.clone(), accepted));
        }
    }
}

// serveConn - one accepted connection: TLS handshake, then HTTP/1 or HTTP/2 until the connection ends.
async fn serve_conn(config: Arc<ServeCfg>, accepted: AcceptedConn) {
    let AcceptedConn { conn, remote, local, idle } = accepted;
    idle.set_timeouts(config.idle_timeout, config.read_timeout, config.write_timeout);
    config.state(&idle, StateNew);
    let served = ServedConn {
        conn_ctx: config.base_ctx.child(),
        remote_addr: peer_text(remote),
        // set by a handler that switched protocols (ConnMeta::take_upgrade): receives the connection once hyper let go of it
        upgrade_slot: Arc::new(parking_lot::Mutex::new(None)),
        local,
        idle,
        config,
    };
    let result = served.run(conn).await;

    // the client connection is gone (or done): cancel everything still running on it. A connection that was taken
    // over lives on, its context ends with the connection (upgradedIo).
    if !matches!(result, Ok(true)) {
        served.conn_ctx.cancel();
    }
    if let Err(error) = result
        && let Some(log) = &served.config.error_log {
            log(&format!("http: serve error from {}: {}", served.remote_addr, error));
        }
    served.config.state(&served.idle, StateClosed);
}

// Go prints an IPv4-mapped peer address of a dual-stack listener as plain IPv4 (net.IP.String), not `[::ffff:a.b.c.d]`.
fn peer_text(remote: Option<std::net::SocketAddr>) -> String {
    let Some(address) = remote else { return String::new() };
    match address {
        std::net::SocketAddr::V6(v6) => match v6.ip().to_ipv4_mapped() {
            Some(v4) => std::net::SocketAddr::new(std::net::IpAddr::V4(v4), v6.port()).to_string(),
            None => address.to_string(),
        },
        _ => address.to_string(),
    }
}

// The hyper service of a connection: every request goes to `serve_one`.
fn connection_service(info: Arc<ConnInfo>) -> impl hyper::service::Service<hyper::Request<hyper::body::Incoming>, Response = hyper::Response<GuardedBody>, Error = std::convert::Infallible, Future: Send> {
    hyper::service::service_fn(move |req: hyper::Request<hyper::body::Incoming>| {
        let info = info.clone();
        async move { Ok::<_, std::convert::Infallible>(serve_one(info, req).await) }
    })
}

// ServedConn - one accepted connection with what serving it needs.
struct ServedConn {
    config: Arc<ServeCfg>,
    idle: IdleHandle,
    remote_addr: String,
    local: Option<std::net::SocketAddr>,
    conn_ctx: Ctx,
    upgrade_slot: UpgradeSlot,
}

impl ServedConn {
    // Serves the connection until it ends; `true` when a handler took it over (a protocol switch).
    async fn run(&self, conn: Conn) -> Result<bool> {
        let (io, tls_state, h2) = self.negotiate(conn).await?;
        if h2 {
            // HTTP/2 owns its stream deadlines: do not pin the connection to the HTTP/1 absolute read deadline.
            self.idle.set_read_deadline_strict(false);
        }

        let tracker = Arc::new(ActiveTracker { n: std::sync::atomic::AtomicUsize::new(0), serve: self.config.clone(), idle: self.idle.clone(), h2, tls: tls_state.clone() });
        let info = Arc::new(ConnInfo {
            serve: self.config.clone(),
            remote: self.remote_addr.clone(),
            tls: tls_state,
            ctx: self.conn_ctx.clone(),
            tracker,
            upgrade: self.upgrade_slot.clone(),
            h2,
        });
        let io = hyper_util::rt::TokioIo::new(io);
        if h2 {
            hyper::server::conn::http2::Builder::new(hyper_util::rt::TokioExecutor::new()).timer(hyper_util::rt::TokioTimer::new()).serve_connection(io, connection_service(info)).await?;
            return Ok(false);
        }
        self.serve_http1(io, info).await
    }

    // The TLS handshake, or on a plain connection the sniff for HTTP/2 with prior knowledge: the stream, its TLS state and
    // whether HTTP/2 is spoken on it.
    async fn negotiate(&self, conn: Conn) -> Result<(Conn, Option<TlsConnInfo>, bool)> {
        let Some(tls) = &self.config.tls else {
            let (io, h2c) = sniff_h2c(conn).await?;
            return Ok((io, None, h2c));
        };
        let start = accept_tls(conn).await?;
        let sni = start.client_hello().server_name().unwrap_or("").to_string();
        let info = ClientHelloInfo { server_name: sni.clone(), local_addr: self.local.map(|address| address.ip().to_string()).unwrap_or_default() };
        let stream = start.into_stream(tls.config_for(&info)?).await?;
        let state = connection_state(stream.get_ref().1, &sni);
        let h2 = state.negotiated_protocol == "h2";
        Ok((Box::new(stream) as Conn, Some(state), h2))
    }

    async fn serve_http1(&self, io: hyper_util::rt::TokioIo<Conn>, info: Arc<ConnInfo>) -> Result<bool> {
        let config = &self.config;
        let mut builder = hyper::server::conn::http1::Builder::new();
        builder.timer(hyper_util::rt::TokioTimer::new());
        // net/http writes the canonical MIME header keys for the standard headers (Content-Type, X-Amz-Request-Id) but the
        // user metadata keys as stored (lower case); hyper lower-cases all of them. Title-casing them all would make
        // clients (botocore keeps the wire case in Metadata) return x-amz-meta-foo as 'Foo', so the lower-case form stays.
        if !config.read_header_timeout.is_zero() {
            builder.header_read_timeout(config.read_header_timeout);
        }
        if config.max_header_bytes >= 8192 {
            builder.max_buf_size(config.max_header_bytes);
        }
        // net/http closeWriteAndWait: when the server ends a connection (error replies to uploads whose body was not
        // read, Connection: close) it half-closes and keeps discarding what the client still sends, so the reply is
        // not destroyed by a TCP reset. hyper would drop the transport right away.
        let parts = builder.serve_connection(io, connection_service(info)).without_shutdown().await?;
        // A handler that answered 101 Switching Protocols takes the connection over (the grid websocket): no
        // deadlines apply to it any more (the new protocol manages its own), and it is not ours to close.
        let taken = self.upgrade_slot.lock().take();
        match taken {
            Some(sender) => {
                let buffered = parts.read_buf.to_vec();
                Ok(self.hand_over(parts.io.into_inner(), buffered, sender))
            }
            None => {
                linger_close(parts.io.into_inner()).await;
                Ok(false)
            }
        }
    }

    // Hands the connection to the handler that switched protocols; `false` when the handler is gone (nobody will close the connection).
    fn hand_over(&self, inner: Conn, buffered: Vec<u8>, sender: tokio::sync::oneshot::Sender<UpgradedConn>) -> bool {
        self.idle.clear_timeouts();
        self.config.state(&self.idle, StateHijacked);
        let upgraded = UpgradedConn { io: Box::new(UpgradedIoAdapter { inner, cancel: Some(self.conn_ctx.clone()) }), buffered };
        sender.send(upgraded).is_ok()
    }
}

// The preface a client opens an HTTP/2 connection with (RFC 9113 3.4).
const H2_PREFACE: &[u8; 24] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";

// sniffH2c - tells HTTP/2 with prior knowledge (h2c, what gRPC clients speak on a plain connection) from HTTP/1 on a plain
// connection: the first bytes are read until they differ from the preface (HTTP/1) or complete it (h2c). A short HTTP/1
// request is not waited for beyond its first differing byte. What was read is put back in front of the connection, both
// protocols read it again from the start.
async fn sniff_h2c(mut connection: Conn) -> std::io::Result<(Conn, bool)> {
    use tokio::io::AsyncReadExt;
    let mut buffer = [0u8; H2_PREFACE.len()];
    let mut have = 0;
    let h2c = loop {
        if buffer[..have] != H2_PREFACE[..have] {
            break false;
        }
        if have == buffer.len() {
            break true;
        }
        match connection.read(&mut buffer[have..]).await? {
            0 => break false,
            n => have += n,
        }
    };
    Ok((Box::new(Rewind { head: buffer[..have].to_vec(), at: 0, inner: connection }), h2c))
}

// Rewind - a connection with bytes that were read from it put back in front.
struct Rewind {
    head: Vec<u8>,
    at: usize,
    inner: Conn,
}

impl tokio::io::AsyncRead for Rewind {
    fn poll_read(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buffer: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        if self.at < self.head.len() {
            let n = (self.head.len() - self.at).min(buffer.remaining());
            buffer.put_slice(&self.head[self.at..self.at + n]);
            self.at += n;
            return std::task::Poll::Ready(Ok(()));
        }
        std::pin::Pin::new(&mut self.inner).poll_read(cx, buffer)
    }
}

impl tokio::io::AsyncWrite for Rewind {
    fn poll_write(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buffer: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
        std::pin::Pin::new(&mut self.inner).poll_write(cx, buffer)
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
async fn linger_close(mut io: Conn) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        let _ = io.shutdown().await;
        let mut buffer = vec![0u8; 16 << 10];
        loop {
            match io.read(&mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
        }
    })
    .await;
}

// activeTracker - turns request start / end on a connection into ConnState transitions.
struct ActiveTracker {
    n: std::sync::atomic::AtomicUsize,
    serve: Arc<ServeCfg>,
    idle: IdleHandle,
    h2: bool,
    tls: Option<TlsConnInfo>,
}

impl ActiveTracker {
    // the `net.Conn` handed to ConnState: the deadline handle, except on HTTP/2 where only the TLS state is offered
    fn notify(&self, state: ConnState) {
        match (&self.tls, self.h2) {
            (Some(tracker), true) => self.serve.state(tracker, state),
            _ => self.serve.state(&self.idle, state),
        }
    }
    fn begin(self: &Arc<Self>) -> ReqGuard {
        if self.n.fetch_add(1, Ordering::SeqCst) == 0 {
            self.notify(StateActive);
        }
        ReqGuard { tracker: self.clone() }
    }
}

// reqGuard - alive from the moment a request is handed to a service until its response is completely written.
struct ReqGuard {
    tracker: Arc<ActiveTracker>,
}

impl Drop for ReqGuard {
    fn drop(&mut self) {
        if self.tracker.n.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.tracker.notify(StateIdle);
        }
    }
}

struct ConnInfo {
    serve: Arc<ServeCfg>,
    remote: String,
    tls: Option<TlsConnInfo>,
    ctx: Ctx,
    tracker: Arc<ActiveTracker>,
    // receives the connection when a handler switched protocols, see ConnMeta::take_upgrade
    upgrade: UpgradeSlot,
    h2: bool,
}

type RespBody = http_body_util::combinators::UnsyncBoxBody<bytes::Bytes, std::io::Error>;

// guardedBody - the response body; completing (or dropping) it ends the request for ConnState purposes.
struct GuardedBody {
    inner: RespBody,
    _guard: ReqGuard,
    _end: Option<surface::ReqEnd>,
}

impl hyper::body::Body for GuardedBody {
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
struct SharedIncoming(std::sync::Arc<std::sync::Mutex<std::pin::Pin<Box<dyn tokio::io::AsyncRead + Send>>>>, std::sync::Arc<std::sync::atomic::AtomicBool>);

impl SharedIncoming {
    // was_polled - did anybody read from the body stream (the service, or the drain)?
    fn was_polled(&self) -> bool {
        self.1.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl tokio::io::AsyncRead for SharedIncoming {
    fn poll_read(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buffer: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        self.1.store(true, std::sync::atomic::Ordering::SeqCst);
        let mut guard = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.as_mut().poll_read(cx, buffer)
    }
}

// drainRequestBody discards the unread part of a request body (up to maxDrainBytes / maxDrainTime).
async fn drain_request_body(mut body: SharedIncoming) {
    use tokio::io::AsyncReadExt;
    const MAX_DRAIN_BYTES: u64 = 256 << 20;
    const MAX_DRAIN_TIME: std::time::Duration = std::time::Duration::from_secs(30);
    let _ = tokio::time::timeout(MAX_DRAIN_TIME, async {
        let mut buffer = vec![0u8; 64 << 10];
        let mut total: u64 = 0;
        while total < MAX_DRAIN_BYTES {
            match body.read(&mut buffer).await {
                Ok(0) | Err(_) => return,
                Ok(n) => total += n as u64,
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
    ci: &ConnInfo,
    front: Arc<dyn FrontService>,
    guard: ReqGuard,
    req: hyper::Request<hyper::body::Incoming>,
) -> hyper::Response<GuardedBody> {
    if expectation(&req).unsupported {
        return expectation_failed(guard);
    }
    let gate = ci.serve.gate.clone();
    if !enter_gate(&gate) {
        return shutdown_reply(guard);
    }
    let (req, end) = admit_front(ci, gate, req);
    let (head, inner) = serve_front(front.serve(req)).await.into_parts();
    hyper::Response::from_parts(head, GuardedBody { inner, _guard: guard, _end: Some(end) })
}

async fn serve_one(ci: Arc<ConnInfo>, req: hyper::Request<hyper::body::Incoming>) -> hyper::Response<GuardedBody> {
    let guard = ci.tracker.begin();
    if let Some(surface) = surface_for(&ci.serve.surfaces, &req).cloned() {
        let gate = ci.serve.gate.clone();
        return serve_surface(SurfaceCall { ci, surface, guard, gate }, req).await;
    }
    if let Some(front) = ci.serve.front.clone() {
        return serve_by_front(&ci, front, guard, req).await;
    }
    let service = ci.serve.fallback.clone();
    let gate = ci.serve.gate.clone();
    serve_fallback(FallbackCall { ci, service, guard, gate }, req).await
}

// The connection-state hook of the server: the deadline handle of an HTTP/1 connection (plain or TLS) switches between the strict
// read limit while it waits for a request and the rolling one while it serves it.
// Go: a *tls.Conn that negotiated h2 owns its stream deadlines (raw = nil), otherwise the TLS layer's underlying conn is the
// DeadlineConn. Serve hands HTTP/2 connections' callbacks the TLS state instead of the deadline handle.
fn rearm_read_deadline(connection: &dyn std::any::Any, state: ConnState) {
    let Some(handle) = connection.downcast_ref::<IdleHandle>() else { return };
    match state {
        StateNew | StateIdle => handle.set_read_deadline_strict(true),
        // net/http has finished reading the headers, including buffered
        // requests. Keep ReadTimeout as a rolling idle limit for uploads.
        StateActive => handle.set_read_deadline_strict(false),
        _ => {}
    }
}

// ServeFn - the `serve func() error` returned by Server.Init
pub(crate) type ServeFn = Box<dyn FnOnce() -> BoxFuture<'static, Result<()>> + Send>;

// Server - extended http.Server supports multiple addresses to serve and enhanced connection handling.
pub struct Server {
    pub http_server: parking_lot::Mutex<HttpServer>,                     // embedded http.Server (Init replaces ConnState through &self)
    pub addrs: Vec<String>,                                              // addresses on which the server listens for new connection.
    pub tcp_options: TCPOptions,                                          // all the configurable TCP conn specific configurable options.
    pub listener_mutex: parking_lot::Mutex<()>,                           // to guard 'listener' field.
    pub listener: parking_lot::Mutex<Option<Arc<HttpListener>>>,         // HTTP listener for all 'Addrs' field.
    pub in_shutdown: Arc<AtomicU32>,                                      // indicates whether the server is in shutdown or not
    pub request_count: Arc<AtomicI32>,                                    // counter holds no. of request in progress.
}

impl Server {
    // GetRequestCount - returns number of request in progress.
    pub fn get_request_count(&self) -> i32 {
        self.request_count.load(Ordering::SeqCst)
    }

    // Init - init HTTP server
    pub async fn initialize(&self, listen_ctx: &Ctx, listen_err_callback: impl Fn(&str, &Error)) -> Result<ServeFn> {
        let listen_ctx: tokio_util::sync::CancellationToken = listen_ctx.to_token();
        // Take a copy of server fields.
        let (tls_config, conn_state): (Option<ServerTlsConfig>, Option<ConnStateFn>) = {
            let guard = self.http_server.lock();
            (guard.tls_config.clone(), guard.conn_state.clone())
        };

        // Create new HTTP listener.
        let (listener, listen_errs) = new_http_listener(listen_ctx, &self.addrs, self.tcp_options.clone()).await;
        self.report_listen_errors(&listen_errs, listen_err_callback)?;
        let listener = listener.unwrap();
        self.open_gate(&listener);

        self.http_server.lock().conn_state = Some(Arc::new(move |connection: &dyn std::any::Any, state: ConnState| {
            rearm_read_deadline(connection, state);
            if let Some(conn_state) = &conn_state {
                conn_state(connection, state);
            }
        }));

        // var l net.Listener = listener
        // if tlsConfig != nil { l = tls.NewListener(listener, tlsConfig) }
        // (TLS wrapping is performed inside HttpServer::Serve, TODO(port))

        let http_server = self.http_server.lock().clone();
        let serve: ServeFn = Box::new(move || async move { http_server.serve(listener, tls_config).await }.boxed());

        Ok(serve)
    }

    // Reports every address that could not be bound; no address bound at all is an error.
    fn report_listen_errors(&self, listen_errs: &[Option<Error>], listen_err_callback: impl Fn(&str, &Error)) -> Result<()> {
        let mut interface_found = false;
        for (address, listen_error) in self.addrs.iter().zip(listen_errs) {
            match listen_error {
                Some(error) => listen_err_callback(address, error),
                None => interface_found = true,
            }
        }
        if interface_found { Ok(()) } else { Err(anyhow!("no available interface found")) }
    }

    // The gate of the surfaces and the fallback: 503 (service unavailable) while the server is in shutdown, and the count
    // of the requests in flight; the listener is the one `shutdown` closes.
    fn open_gate(&self, listener: &Arc<HttpListener>) {
        let _guard = self.listener_mutex.lock();
        let mut http_server = self.http_server.lock();
        http_server.surface_gate = Some(SurfaceGate { in_shutdown: self.in_shutdown.clone(), request_count: self.request_count.clone() });
        *self.listener.lock() = Some(listener.clone());
    }

    // Shutdown - shuts down HTTP server.
    pub fn shutdown(&self) -> Result<()> {
        let guard = self.listener_mutex.lock();
        if self.listener.lock().is_none() {
            drop(guard);
            return Err(http_err_server_closed());
        }
        drop(guard);

        if self.in_shutdown.fetch_add(1, Ordering::SeqCst) + 1 > 1 {
            // shutdown in progress
            return Err(http_err_server_closed());
        }

        // Close underneath HTTP listener.
        let guard = self.listener_mutex.lock();
        let error = self.listener.lock().as_ref().unwrap().close();
        drop(guard);
        error?;

        // Wait for opened connection to be closed up to Shutdown timeout.
        Ok(())
    }

    // UseIdleTimeout configure idle connection timeout
    pub fn use_idle_timeout(&mut self, timeout: Duration) -> &mut Server {
        self.http_server.get_mut().idle_timeout = timeout;
        self
    }

    // UseReadTimeout configure connection request read timeout.
    pub fn use_read_timeout(&mut self, timeout: Duration) -> &mut Server {
        self.http_server.get_mut().read_timeout = timeout;
        self
    }

    // UseReadHeaderTimeout configure read header timeout
    pub fn use_read_header_timeout(&mut self, timeout: Duration) -> &mut Server {
        self.http_server.get_mut().read_header_timeout = timeout;
        self
    }

    // UseWriteTimeout configure connection response write timeout.
    pub fn use_write_timeout(&mut self, timeout: Duration) -> &mut Server {
        self.http_server.get_mut().write_timeout = timeout;
        self
    }

    // UseFallback configures the service that answers what no surface claims when no front service is installed (an `axum::Router` is one)
    pub fn use_fallback<S>(&mut self, service: S) -> &mut Server
    where
        S: tower::Service<hyper::Request<axum::body::Body>, Response = hyper::Response<axum::body::Body>, Error = std::convert::Infallible>
            + Clone
            + Send
            + Sync
            + 'static,
        S::Future: Send + 'static,
    {
        self.http_server.get_mut().fallback = Some(box_fallback(service));
        self
    }

    // UseSurfaces configures the axum routers that serve their paths before the fallback
    pub fn use_surfaces(&mut self, surfaces: Vec<Surface>) -> &mut Server {
        self.http_server.get_mut().surfaces = surfaces;
        self
    }

    // UseFrontService installs the service that answers every request no surface claims (the fallback is not asked then)
    pub fn use_front_service(&mut self, f: Arc<dyn FrontService>) -> &mut Server {
        self.http_server.get_mut().front = Some(f);
        self
    }

    // UseSourceTrust sets which peers may tell the server where a request came from (X-Forwarded-For and the like)
    pub fn use_source_trust(&mut self, trust: Arc<SourceTrust>) -> &mut Server {
        self.http_server.get_mut().source_trust = trust;
        self
    }

    // UseTLSConfig pass configured TLSConfig for this HTTP *Server
    pub fn use_tls_config(&mut self, config: Option<ServerTlsConfig>) -> &mut Server {
        self.http_server.get_mut().tls_config = config;
        self
    }

    // UseBaseContext use custom base context for this HTTP *Server
    pub fn use_base_context(&mut self, ctx: &Ctx) -> &mut Server {
        let ctx: tokio_util::sync::CancellationToken = ctx.to_token();
        self.http_server.get_mut().base_context = Some(Arc::new(move || ctx.clone()));
        self
    }

    // UseCustomLogger use customized logger for this HTTP *Server
    pub fn use_custom_logger(&mut self, logger: Arc<dyn Fn(&str) + Send + Sync>) -> &mut Server {
        self.http_server.get_mut().error_log = Some(logger);
        self
    }

    // UseTCPOptions use custom TCP options on raw socket
    pub fn use_tcp_options(&mut self, options: TCPOptions) -> &mut Server {
        self.tcp_options = options;
        self
    }
}

// NewServer - creates new HTTP server using given arguments.
pub fn new_server(addrs: Vec<String>) -> Server {
    let mut http_server = Server {
        http_server: parking_lot::Mutex::new(HttpServer::default()),
        addrs: addrs,
        tcp_options: TCPOptions::default(),
        listener_mutex: parking_lot::Mutex::new(()),
        listener: parking_lot::Mutex::new(None),
        in_shutdown: Arc::new(AtomicU32::new(0)),
        request_count: Arc::new(AtomicI32::new(0)),
    };
    // This is not configurable for now.
    http_server.http_server.get_mut().max_header_bytes = DEFAULT_MAX_HEADER_BYTES;
    http_server
}
