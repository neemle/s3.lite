use crate::internal::http::server::ConnState::*;
use crate::internal::http::dial_dnscache::Conn;
use crate::internal::http::front::{FrontBody, FrontService};
use crate::internal::http::listener::{AcceptedConn, HttpListener, IdleHandle, TCPOptions, new_http_listener};
use crate::internal::http::tlsconf::{ServerTls, connection_state};
use crate::internal::http::tlsverify::accept_tls;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::time::Duration;
use futures::future::BoxFuture;
use futures::FutureExt;
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};
use tokio_util::sync::CancellationToken;
use crate::internal::handlers::SourceTrust;
use s3lite_ctx::Ctx;
use s3lite_tlskit::{ClientHelloInfo, ServerTlsConfig, TlsConnInfo};
use crate::internal::http::server::fallback::{
    Fallback, FallbackCall, box_fallback, expectation, expectation_failed, not_found_fallback,
    serve_fallback,
};
use crate::internal::http::server::surface::{
    ClaimFn, ConnMeta, Surface, SurfaceCall, SurfaceGate, admit_front, enter_gate, serve_surface,
    shutdown_reply, surface_for,
};
use crate::internal::http::server::upgrade::{UpgradeSlot, UpgradedConn, UpgradedIo, UpgradedIoAdapter};
use crate::internal::http::server::constants::{DEFAULT_MAX_HEADER_BYTES, H2_PREFACE};
use crate::internal::http::server::conn_state::ConnState;
use crate::internal::http::server::http_server::HttpServer;
use crate::internal::http::server::serve_cfg::ServeCfg;
use crate::internal::http::server::served_conn::ServedConn;
use crate::internal::http::server::rewind::Rewind;
use crate::internal::http::server::req_guard::ReqGuard;
use crate::internal::http::server::conn_info::ConnInfo;
use crate::internal::http::server::guarded_body::GuardedBody;
use crate::internal::http::server::shared_incoming::SharedIncoming;
use crate::internal::http::server::server::Server;

// 1 * humanize.MiByte

// ---- stand-ins for Go's net/http server types ----

// http_ErrServerClosed - stand-in for http.ErrServerClosed
pub(crate) fn http_err_server_closed() -> Error {
    anyhow!("http: Server closed")
}

// serveConn - one accepted connection: TLS handshake, then HTTP/1 or HTTP/2 until the connection ends.
pub(super) async fn serve_conn(config: Arc<ServeCfg>, accepted: AcceptedConn) {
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
pub(super) fn connection_service(info: Arc<ConnInfo>) -> impl hyper::service::Service<hyper::Request<hyper::body::Incoming>, Response = hyper::Response<GuardedBody>, Error = std::convert::Infallible, Future: Send> {
    hyper::service::service_fn(move |req: hyper::Request<hyper::body::Incoming>| {
        let info = info.clone();
        async move { Ok::<_, std::convert::Infallible>(serve_one(info, req).await) }
    })
}

// sniffH2c - tells HTTP/2 with prior knowledge (h2c, what gRPC clients speak on a plain connection) from HTTP/1 on a plain
// connection: the first bytes are read until they differ from the preface (HTTP/1) or complete it (h2c). A short HTTP/1
// request is not waited for beyond its first differing byte. What was read is put back in front of the connection, both
// protocols read it again from the start.
pub(super) async fn sniff_h2c(mut connection: Conn) -> std::io::Result<(Conn, bool)> {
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

// lingerClose - shutdown(write), then discard incoming data until the peer closes (bounded).
pub(super) async fn linger_close(mut io: Conn) {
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

// drainRequestBody discards the unread part of a request body (up to maxDrainBytes / maxDrainTime).
pub(super) async fn drain_request_body(mut body: SharedIncoming) {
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
pub(super) fn rearm_read_deadline(connection: &dyn std::any::Any, state: ConnState) {
    let Some(handle) = connection.downcast_ref::<IdleHandle>() else { return };
    match state {
        StateNew | StateIdle => handle.set_read_deadline_strict(true),
        // net/http has finished reading the headers, including buffered
        // requests. Keep ReadTimeout as a rolling idle limit for uploads.
        StateActive => handle.set_read_deadline_strict(false),
        _ => {}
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
