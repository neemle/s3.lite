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
use crate::vendor::net_http as nh;
use s3lite_urlkit as nu;

mod bridge;
mod surface;
pub use bridge::serve_shim;
pub use surface::{ClaimFn, ConnMeta, Surface, SurfaceGate};
use surface::{SurfaceCall, serve_surface, surface_for};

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

// Handler - stand-in for http.Handler
pub trait Handler: Send + Sync {
    fn ServeHTTP(&self, w: &mut dyn ResponseWriter, r: &mut HttpRequest);
}

// http.HandlerFunc
impl<F: Fn(&mut dyn ResponseWriter, &mut HttpRequest) + Send + Sync> Handler for F {
    fn ServeHTTP(&self, w: &mut dyn ResponseWriter, r: &mut HttpRequest) {
        self(w, r)
    }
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
    pub Handler: Option<nh::Handler>,
    pub TLSConfig: Option<ServerTlsConfig>,
    pub ConnState: Option<ConnStateFn>,
    pub IdleTimeout: Duration,
    pub ReadTimeout: Duration,
    pub ReadHeaderTimeout: Duration,
    pub WriteTimeout: Duration,
    pub MaxHeaderBytes: usize,
    pub BaseContext: Option<Arc<dyn Fn() -> CancellationToken + Send + Sync>>,
    pub ErrorLog: Option<Arc<dyn Fn(&str) + Send + Sync>>, // *log.Logger
    // axum routers served before `Handler` (see surface.rs)
    pub Surfaces: Vec<Surface>,
    pub SurfaceGate: Option<SurfaceGate>,
    pub Front: Option<Arc<dyn FrontService>>,              // answers the requests it claims before the handler (W11 spike)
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
//   ConnState          -> StateNew on accept, StateActive when a request is handed to the handler (headers are read),
//                         StateIdle when its response is complete, StateClosed when the connection ends.
//   BaseContext        -> parent of the connection context; the request context is a child of the connection context
//                         and is canceled when the handler returns or the client connection goes away.
//   RemoteAddr / TLS   -> populated on every request.

struct serveCfg {
    handler: nh::Handler,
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
        let handler = match &self.Handler {
            Some(h) => h.clone(),
            None => return Err(anyhow!("http: nil Handler")),
        };
        let cfg = Arc::new(serveCfg {
            handler,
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

    // set by a handler that switched protocols (nh::ConnUpgrader): receives the connection once hyper let go of it
    let upgradeSlot: Arc<parking_lot::Mutex<Option<tokio::sync::oneshot::Sender<nh::UpgradedConn>>>> = Arc::new(parking_lot::Mutex::new(None));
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
                let up = nh::UpgradedConn { io: Box::new(upgradedIo { inner, cancel: Some(cancelOnDrop) }), buffered: parts.read_buf.to_vec() };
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

// reqGuard - alive from the moment a request is handed to the handler until its response is completely written.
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
    // receives the connection when a handler switched protocols, see nh::ConnUpgrader
    upgrade: Arc<parking_lot::Mutex<Option<tokio::sync::oneshot::Sender<nh::UpgradedConn>>>>,
    h2: bool,
}

// upgradedIo - a connection a handler took over (websocket upgrade): dropping it ends the connection's context.
struct upgradedIo {
    inner: Conn,
    cancel: Option<Ctx>,
}

impl Drop for upgradedIo {
    fn drop(&mut self) {
        if let Some(c) = self.cancel.take() {
            c.cancel();
        }
    }
}

impl tokio::io::AsyncRead for upgradedIo {
    fn poll_read(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl tokio::io::AsyncWrite for upgradedIo {
    fn poll_write(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
        std::pin::Pin::new(&mut self.inner).poll_write(cx, buf)
    }
    fn poll_flush(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.inner).poll_flush(cx)
    }
    fn poll_shutdown(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.inner).poll_shutdown(cx)
    }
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

// chanResponseWriter - ResponseWriter that streams the handler output to hyper through a bounded channel, so a slow
// client slows the handler down instead of buffering the whole response in memory.
struct chanResponseWriter {
    header: nh::Header,
    wroteHeader: bool,
    head_tx: Option<tokio::sync::oneshot::Sender<(i32, nh::Header)>>,
    body_tx: tokio::sync::mpsc::Sender<bytes::Bytes>,
    upgrade: Arc<parking_lot::Mutex<Option<tokio::sync::oneshot::Sender<nh::UpgradedConn>>>>,
    h2: bool,
    // net/http sniffs the Content-Type from the first body bytes when the handler set none: the reply head waits for
    // the first Write (or Flush / handler return) in that case.
    pending: Option<(i32, nh::Header)>,
    // Chunks a synchronous Write could not hand to the full channel. A sync fn cannot wait for room (no block_on: that
    // would park a runtime worker, and on a 1-worker runtime nobody would be left to drain the channel), so it queues
    // here, behind everything older. The async paths (WriteAsync, the end of the request) wait for room and drain it.
    spill: spillQueue,
}

// maxSpillBytes - how much a sync Write may queue before it has to wait (see writeBody).
const maxSpillBytes: usize = 8 << 20;

// spillQueue - FIFO of body chunks with a running byte count.
#[derive(Default)]
struct spillQueue {
    q: std::collections::VecDeque<bytes::Bytes>,
    bytes: usize,
}

impl spillQueue {
    fn is_empty(&self) -> bool {
        self.q.is_empty()
    }
    fn push_back(&mut self, c: bytes::Bytes) {
        self.bytes += c.len();
        self.q.push_back(c);
    }
    fn push_front(&mut self, c: bytes::Bytes) {
        self.bytes += c.len();
        self.q.push_front(c);
    }
    fn pop_front(&mut self) -> Option<bytes::Bytes> {
        let c = self.q.pop_front()?;
        self.bytes -= c.len();
        Some(c)
    }
    fn clear(&mut self) {
        self.q.clear();
        self.bytes = 0;
    }
}

impl chanResponseWriter {
    // sendPending - sends the reply head that WriteHeader held back for content sniffing.
    fn sendPending(&mut self, firstBody: &[u8]) {
        if let Some((code, mut hdr)) = self.pending.take() {
            if !firstBody.is_empty() {
                hdr.Set("Content-Type", &nh::DetectContentType(firstBody));
            }
            if let Some(tx) = self.head_tx.take() {
                let _ = tx.send((code, hdr));
            }
        }
    }

    // beginWrite - the part of Write that precedes the body bytes: the implicit WriteHeader(200) and the reply head.
    fn beginWrite(&mut self, b: &[u8]) {
        if !self.wroteHeader {
            self.WriteHeader(200);
        }
        self.sendPending(b);
    }

    // trySpilled - hands queued chunks to the channel, oldest first, as far as it has room. Err: the client is gone.
    fn trySpilled(&mut self) -> Result<()> {
        use tokio::sync::mpsc::error::TrySendError;
        while let Some(chunk) = self.spill.pop_front() {
            match self.body_tx.try_send(chunk) {
                Ok(()) => {}
                Err(TrySendError::Full(chunk)) => {
                    self.spill.push_front(chunk);
                    return Ok(());
                }
                Err(TrySendError::Closed(_)) => {
                    self.spill.clear();
                    return Err(anyhow!("write: broken pipe"));
                }
            }
        }
        Ok(())
    }

    // drainSpilled - waits (async, back-pressured) until every queued chunk is in the channel. A chunk leaves the queue
    // only once there is room for it, so dropping the future never loses or reorders data.
    async fn drainSpilled(&mut self) -> Result<()> {
        while !self.spill.is_empty() {
            let Ok(permit) = self.body_tx.reserve().await else {
                self.spill.clear();
                return Err(anyhow!("write: broken pipe"));
            };
            if let Some(chunk) = self.spill.pop_front() {
                permit.send(chunk);
            }
        }
        Ok(())
    }

    // writeBody - Write for sync callers: the chunk goes to the channel, or behind the queued ones when it is full. A sync
    // fn cannot wait without holding its thread, so the queue absorbs up to maxSpillBytes; a caller that is still
    // ahead of the client beyond that (a sync loop, e.g. the s3select message writer) waits through the forced-sync
    // adapter util::block_on, like Go's blocked Write. Async handlers use WriteAsync and never get here.
    fn writeBody(&mut self, mut chunk: bytes::Bytes) -> Result<()> {
        use tokio::sync::mpsc::error::TrySendError;
        self.trySpilled()?;
        if self.spill.is_empty() {
            match self.body_tx.try_send(chunk) {
                Ok(()) => return Ok(()),
                Err(TrySendError::Closed(_)) => return Err(anyhow!("write: broken pipe")),
                Err(TrySendError::Full(c)) => chunk = c,
            }
        }
        let over = self.spill.bytes + chunk.len() > maxSpillBytes;
        self.spill.push_back(chunk);
        if over {
            return s3lite_rt::block_on(self.drainSpilled());
        }
        Ok(())
    }

    // writeBodyAsync - Go's blocking channel send: waits for room instead of queueing, so a slow client slows the
    // handler down (and only this task: the worker thread is free to run others meanwhile).
    async fn writeBodyAsync(&mut self, b: &[u8]) -> Result<usize> {
        self.beginWrite(b);
        self.drainSpilled().await?;
        if !b.is_empty() {
            let Ok(permit) = self.body_tx.reserve().await else {
                return Err(anyhow!("write: broken pipe"));
            };
            permit.send(bytes::Bytes::copy_from_slice(b));
        }
        Ok(b.len())
    }
}

impl nh::ResponseWriter for chanResponseWriter {
    fn Header(&mut self) -> &mut nh::Header {
        &mut self.header
    }
    fn HeaderSnapshot(&self) -> Option<nh::Header> {
        Some(self.header.clone())
    }
    fn Write(&mut self, b: &[u8]) -> Result<usize> {
        self.beginWrite(b);
        if !b.is_empty() {
            self.writeBody(bytes::Bytes::copy_from_slice(b))?;
        }
        Ok(b.len())
    }
    fn WriteAsync<'a>(&'a mut self, b: &'a [u8]) -> BoxFuture<'a, Result<usize>> {
        Box::pin(self.writeBodyAsync(b))
    }
    fn WriteHeader(&mut self, statusCode: i32) {
        if self.wroteHeader {
            return;
        }
        self.wroteHeader = true;
        let hdr = self.header.Clone();
        // net/http: bodyAllowedForStatus && no Content-Type && no Content-Encoding && no Transfer-Encoding -> sniff
        let bodyAllowed = !((100..200).contains(&statusCode) || statusCode == 204 || statusCode == 304);
        if bodyAllowed && !hdr.Has("Content-Type") && hdr.Get("Content-Encoding").is_empty() && !hdr.Has("Transfer-Encoding") {
            self.pending = Some((statusCode, hdr));
            return;
        }
        if let Some(tx) = self.head_tx.take() {
            let _ = tx.send((statusCode, hdr));
        }
    }
    fn as_flusher(&mut self) -> Option<&mut dyn nh::Flusher> {
        Some(self)
    }
    fn as_upgrader(&mut self) -> Option<&mut dyn nh::ConnUpgrader> {
        Some(self)
    }
}

impl nh::ConnUpgrader for chanResponseWriter {
    // Answers 101 (hyper switches the connection to "upgraded" once the reply is written, and serveConn then hands
    // the transport to the waiting future).
    fn Upgrade(&mut self) -> Result<BoxFuture<'static, Result<nh::UpgradedConn>>> {
        if self.h2 {
            return Err(anyhow!("http: HTTP/2 connections cannot be upgraded"));
        }
        if self.wroteHeader {
            return Err(anyhow!("http: reply already started"));
        }
        let (tx, rx) = tokio::sync::oneshot::channel();
        *self.upgrade.lock() = Some(tx);
        self.WriteHeader(101);
        Ok(Box::pin(async move { rx.await.map_err(|_| anyhow!("http: connection closed before the upgrade completed")) }))
    }
}

impl nh::Flusher for chanResponseWriter {
    fn Flush(&mut self) {
        if !self.wroteHeader {
            self.WriteHeader(200);
        }
        self.sendPending(&[]);
        let _ = self.trySpilled(); // a gone client shows on the next Write
    }
}

// sharedIncoming - AsyncRead handle on the request body stream; every clone reads the same stream.
struct sharedIncoming(std::sync::Arc<std::sync::Mutex<std::pin::Pin<Box<dyn tokio::io::AsyncRead + Send>>>>, std::sync::Arc<std::sync::atomic::AtomicBool>);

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

// panicMessage - the text of a panic payload (`panic!("..")` carries a &str or a String).
fn panicMessage(rec: &(dyn std::any::Any + Send)) -> String {
    match (rec.downcast_ref::<&str>(), rec.downcast_ref::<String>()) {
        (Some(s), _) => s.to_string(),
        (_, Some(s)) => s.clone(),
        _ => "panic with a non-string payload".to_string(),
    }
}

// recoverHandlerPanic - what net/http does when a handler panics: the panic is logged and only this request ends. The
// reply is a bare 500 when the head has not gone out yet (s3.lite's criticalErrorHandler, further out, answers InternalError
// before this is reached); once the head is out the connection is cut, as net/http does, so the client sees the failure.
fn recoverHandlerPanic(w: &mut chanResponseWriter, r: &nh::Request, rec: &(dyn std::any::Any + Send), errorLog: &Option<Arc<dyn Fn(&str) + Send + Sync>>, aborted: &std::sync::atomic::AtomicBool) {
    let line = format!("http: panic serving {}: {} {}: {}", r.RemoteAddr, r.Method, r.RequestURI, panicMessage(rec));
    match errorLog {
        Some(log) => log(&line),
        None => eprintln!("{}", line),
    }
    if w.head_tx.is_none() {
        aborted.store(true, std::sync::atomic::Ordering::SeqCst);
        return;
    }
    // a head held back for content sniffing was never sent: replace it
    w.pending = None;
    w.wroteHeader = false;
    w.header = nh::Header::new();
    nh::Error(w, "Internal Server Error", 500);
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

async fn serve_one(ci: Arc<connInfo>, req: hyper::Request<hyper::body::Incoming>) -> hyper::Response<guardedBody> {
    use http_body_util::BodyExt;
    use futures::TryStreamExt;
    let guard = ci.tracker.begin();
    if let Some(surface) = surface_for(&ci.cfg.surfaces, &req).cloned() {
        let gate = ci.cfg.gate.clone();
        return serve_surface(SurfaceCall { ci, surface, guard, gate }, req).await;
    }
    if let Some(front) = ci.cfg.front.as_ref().filter(|f| f.claims(&req)) {
        let mut req = req;
        req.extensions_mut().insert(RemoteAddr(ci.remote.clone()));
        let (head, inner) = serve_front(front.serve(req)).await.into_parts();
        return hyper::Response::from_parts(head, guardedBody { inner, _guard: guard, _end: None });
    }
    let (parts, body) = req.into_parts();
    let emptyBody = hyper::body::Body::is_end_stream(&body);
    let rawURI = parts.uri.path_and_query().map(|p| p.as_str().to_string()).unwrap_or_else(|| "/".to_string());
    let mut u = nu::ParseRequestURI(&rawURI).unwrap_or_default();
    let mut header = nh::Header::new();
    for (k, v) in parts.headers.iter() {
        // header values are arbitrary bytes (Go keeps them as is): keep every byte (see msgp::GoStringFromBytes)
        header.AddBytes(k.as_str(), v.as_bytes());
    }
    // HTTP/2 carries the host in :authority, HTTP/1 in the Host header
    let host = match header.Get("Host") {
        h if !h.is_empty() => h,
        _ => parts.uri.authority().map(|a| a.as_str().to_string()).unwrap_or_default(),
    };
    u.Host = host.clone();
    let mut r = nh::Request::new(parts.method.as_str(), u);
    r.Host = host;
    r.RequestURI = rawURI;
    let (maj, min) = match parts.version {
        hyper::Version::HTTP_10 => (1, 0),
        hyper::Version::HTTP_2 => (2, 0),
        _ => (1, 1),
    };
    r.Proto = format!("HTTP/{}.{}", maj, min);
    r.ProtoMajor = maj;
    r.ProtoMinor = min;
    r.RemoteAddr = ci.remote.clone();
    r.TLS = ci.tls.clone();
    // net/http server semantics: no Content-Length and no Transfer-Encoding means an empty body (0), not unknown (-1).
    r.ContentLength = match header.Get("Content-Length").parse::<i64>() {
        Ok(n) => n,
        // HTTP/2 has no Transfer-Encoding: a request with a body but no Content-Length is of unknown length.
        Err(_) => if header.Has("Transfer-Encoding") || (maj == 2 && !emptyBody) { -1 } else { 0 },
    };
    r.Header = header;
    // net/http (HTTP/1): an Expect header without the 100-continue token is answered with 417 before any handler runs
    let expectHdr = r.Header.Get("Expect");
    if maj == 1 && !expectHdr.is_empty() && !expectHdr.split(',').any(|t| t.trim().eq_ignore_ascii_case("100-continue")) {
        let inner: respBody = http_body_util::Empty::<bytes::Bytes>::new().map_err(|never| match never {}).boxed_unsync();
        return hyper::Response::builder()
            .status(hyper::StatusCode::EXPECTATION_FAILED)
            .header(hyper::header::CONNECTION, "close")
            .header(hyper::header::CONTENT_LENGTH, "0")
            .body(guardedBody { inner, _guard: guard, _end: None })
            .unwrap();
    }
    let r_content_length = r.ContentLength;
    let stream = body.into_data_stream().map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e));
    // The request body is shared with the drain below: the handler may move or drop its handle (error replies,
    // streaming readers that take the body), and dropping hyper's Incoming with unread data makes hyper close the
    // connection, which resets it while the client is still uploading and the client never sees the reply.
    let shared = std::sync::Arc::new(std::sync::Mutex::new(Box::pin(tokio_util::io::StreamReader::new(Box::pin(stream))) as std::pin::Pin<Box<dyn tokio::io::AsyncRead + Send>>));
    // Polling the body makes hyper answer "Expect: 100-continue" with 100 Continue; after the final reply was sent that
    // would confuse the client, so a body nobody asked for is only drained when no 100-continue is pending.
    let polled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let expect100 = r.Header.Get("Expect").eq_ignore_ascii_case("100-continue");
    let drainHandle = sharedIncoming(shared.clone(), polled.clone());
    let drainPolled = polled.clone();
    let headPolled = polled.clone();
    let closeAfterExpect = maj == 1 && expect100;
    r.Body = nh::Body::from_async_reader(sharedIncoming(shared, polled));
    // the request context ends when the handler returns or the client connection goes away
    let reqCtx = ci.ctx.child();
    r.ctx = Some(reqCtx.clone());

    let (head_tx, head_rx) = tokio::sync::oneshot::channel();
    let (body_tx, mut body_rx) = tokio::sync::mpsc::channel::<bytes::Bytes>(16);
    let handler = ci.cfg.handler.clone();
    let upgradeSlot = ci.upgrade.clone();
    let upgradeH2 = ci.h2;
    // set when the handler panicked after the reply head went out: the body stream then fails and hyper cuts the connection
    let aborted = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let abortedTask = aborted.clone();
    let errorLog = ci.cfg.errorLog.clone();
    tokio::spawn(async move {
        let mut w = chanResponseWriter { header: nh::Header::new(), wroteHeader: false, head_tx: Some(head_tx), body_tx, upgrade: upgradeSlot, h2: upgradeH2, pending: None, spill: Default::default() };
        // net/http recovers a handler panic per request (it never reaches the accept loop or other connections)
        let served = std::panic::AssertUnwindSafe(handler.ServeHTTP(&mut w, &mut r)).catch_unwind().await;
        if let Err(rec) = served {
            recoverHandlerPanic(&mut w, &r, rec.as_ref(), &errorLog, &abortedTask);
        }
        if !w.wroteHeader {
            nh::ResponseWriter::WriteHeader(&mut w, 200);
        }
        // net/http sets "Content-Length: 0" for a reply the handler finished without writing a body
        if let Some((_, hdr)) = w.pending.as_mut()
            && !hdr.Has("Content-Length") && !hdr.Has("Transfer-Encoding") {
                hdr.Set("Content-Length", "0");
            }
        w.sendPending(&[]);
        let _ = w.drainSpilled().await; // what sync Writes queued: wait for the client to take it
        drop(w); // completes the response
        reqCtx.cancel();
        // net/http discards what is left of the request body so the reply reaches a client that is still sending
        // (and the connection can be reused); bounded here by size and time.
        if !expect100 || drainPolled.load(std::sync::atomic::Ordering::SeqCst) {
            drainRequestBody(drainHandle).await;
        }
    });

    let (status, hdr) = match head_rx.await {
        Ok(h) => h,
        Err(_) => (500, nh::Header::new()), // handler panicked / dropped the writer
    };
    let mut resp = hyper::Response::builder().status(hyper::StatusCode::from_u16(status as u16).unwrap_or(hyper::StatusCode::OK));
    // net/http: an "Expect: 100-continue" request whose body was never read (no 100 Continue was sent, so the client
    // may or may not send the body) is answered with "Connection: close"; otherwise the body bytes the client sends
    // anyway would be parsed as the next request on the connection.
    if closeAfterExpect && status != 101 && !headPolled.load(std::sync::atomic::Ordering::SeqCst) && r_content_length != 0 {
        resp = resp.header(hyper::header::CONNECTION, "close");
    }
    // net/http writes the response header sorted by key (Header.Write -> sortedKeyValues)
    let mut sortedHdr: Vec<(&String, &Vec<String>)> = hdr.iter().collect();
    sortedHdr.sort_by(|a, b| a.0.cmp(b.0));
    for (k, vs) in sortedHdr {
        // net/http drops a handler's Content-Length for a status that has no body (the handlers write `Content-Length: 0`
        // with their 204 responses; Go sends none)
        if (status == 204 || (100..200).contains(&status)) && k.eq_ignore_ascii_case("content-length") {
            continue;
        }
        for v in vs {
            if let (Ok(n), Ok(v)) = (hyper::header::HeaderName::from_bytes(k.as_bytes()), hyper::header::HeaderValue::from_bytes(&hdr.WireBytes(v))) {
                resp = resp.header(n, v);
            }
        }
    }
    // a protocol switch has no body (and the handler stays busy for as long as the new protocol runs)
    let inner: respBody = if status == 101 {
        http_body_util::Empty::<bytes::Bytes>::new().map_err(|never| match never {}).boxed_unsync()
    } else {
        let stream = futures::stream::unfold((body_rx, aborted), |(mut rx, aborted)| async move {
            match rx.recv().await {
                Some(b) => Some((Ok::<_, std::io::Error>(hyper::body::Frame::data(b)), (rx, aborted))),
                None if aborted.swap(false, std::sync::atomic::Ordering::SeqCst) => {
                    let err = std::io::Error::new(std::io::ErrorKind::ConnectionAborted, "handler panicked after the reply started");
                    Some((Err(err), (rx, aborted)))
                }
                None => None,
            }
        });
        http_body_util::StreamBody::new(stream).boxed_unsync()
    };
    resp.body(guardedBody { inner, _guard: guard, _end: None }).unwrap()
}

// ServeFn - the `serve func() error` returned by Server.Init
pub type ServeFn = Box<dyn FnOnce() -> BoxFuture<'static, Result<()>> + Send>;

// Server - extended http.Server supports multiple addresses to serve and enhanced connection handling.
pub struct Server {
    pub http_Server: parking_lot::Mutex<HttpServer>,                     // embedded http.Server (Init replaces Handler/ConnState through &self)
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
        let (tlsConfig, handler, connState): (Option<ServerTlsConfig>, Option<nh::Handler>, Option<ConnStateFn>) = {
            let g = self.http_Server.lock();
            (g.TLSConfig.clone(), g.Handler.clone(), g.ConnState.clone()) // if srv.Handler holds non-synced state -> possible data race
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

        // Wrap given handler to do additional
        // * return 503 (service unavailable) if the server in shutdown.
        let inShutdown = self.inShutdown.clone();
        let requestCount = self.requestCount.clone();
        let wrappedHandler = nh::HandlerFunc::from_async(move |w, r| {
            let inShutdown = inShutdown.clone();
            let requestCount = requestCount.clone();
            let handler = handler.clone();
            Box::pin(async move {
                // If server is in shutdown.
                if inShutdown.load(Ordering::SeqCst) != 0 {
                    // To indicate disable keep-alive, server is shutting down.
                    w.Header().Set(Connection, "close");

                    // Add 1 minute retry header, incase-client wants to honor it
                    w.Header().Set(RetryAfter, "60");

                    w.WriteHeader(http::StatusCode::SERVICE_UNAVAILABLE.as_u16() as i32);
                    let _ = w.Write(http_ErrServerClosed().to_string().as_bytes());
                    return;
                }

                requestCount.fetch_add(1, Ordering::SeqCst);
                // defer atomic.AddInt32(&srv.requestCount, -1)
                struct Dec(Arc<AtomicI32>);
                impl Drop for Dec {
                    fn drop(&mut self) {
                        self.0.fetch_sub(1, Ordering::SeqCst);
                    }
                }
                let _dec = Dec(requestCount.clone());

                // Handle request using passed handler.
                handler.as_ref().unwrap().ServeHTTP(w, r).await;
            })
        });

        {
            let _g = self.listenerMutex.lock();
            let mut g = self.http_Server.lock();
            g.Handler = Some(wrappedHandler);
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

    // UseHandler configure final handler for this HTTP *Server
    pub fn UseHandler(&mut self, h: nh::Handler) -> &mut Server {
        self.http_Server.get_mut().Handler = Some(h);
        self
    }

    // UseSurfaces configures the axum routers that serve their paths before the handler
    pub fn UseSurfaces(&mut self, surfaces: Vec<Surface>) -> &mut Server {
        self.http_Server.get_mut().Surfaces = surfaces;
        self
    }

    // UseFrontService installs a service that answers the requests it claims before the handler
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
