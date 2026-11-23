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
use crate::internal::http::server::conn_state::ConnState;
use crate::internal::http::server::conn_state_fn::ConnStateFn;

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

pub(super) struct ServeCfg {
    pub(super) fallback: Fallback,
    pub(super) tls: Option<ServerTls>,
    pub(super) conn_state: Option<ConnStateFn>,
    pub(super) idle_timeout: Duration,
    pub(super) read_timeout: Duration,
    pub(super) read_header_timeout: Duration,
    pub(super) write_timeout: Duration,
    pub(super) max_header_bytes: usize,
    pub(super) base_ctx: Ctx,
    pub(super) error_log: Option<Arc<dyn Fn(&str) + Send + Sync>>,
    pub(super) surfaces: Vec<Surface>,
    pub(super) gate: Option<SurfaceGate>,
    pub(super) front: Option<Arc<dyn FrontService>>,
    pub(super) source_trust: Arc<SourceTrust>,
}

impl ServeCfg {
pub(super) fn state(&self, connection: &dyn std::any::Any, state: ConnState) {
        if let Some(f) = &self.conn_state {
            f(connection, state);
        }
    }
}
