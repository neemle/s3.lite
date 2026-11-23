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
use crate::internal::http::server::server_serve::{connection_service, linger_close, sniff_h2c};
use crate::internal::http::server::serve_cfg::ServeCfg;
use crate::internal::http::server::active_tracker::ActiveTracker;
use crate::internal::http::server::conn_info::ConnInfo;

// ServedConn - one accepted connection with what serving it needs.
pub(super) struct ServedConn {
    pub(super) config: Arc<ServeCfg>,
    pub(super) idle: IdleHandle,
    pub(super) remote_addr: String,
    pub(super) local: Option<std::net::SocketAddr>,
    pub(super) conn_ctx: Ctx,
    pub(super) upgrade_slot: UpgradeSlot,
}

impl ServedConn {
// Serves the connection until it ends; `true` when a handler took it over (a protocol switch).
    pub(super) async fn run(&self, conn: Conn) -> Result<bool> {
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
