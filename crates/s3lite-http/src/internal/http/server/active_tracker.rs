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
use crate::internal::http::server::serve_cfg::ServeCfg;
use crate::internal::http::server::req_guard::ReqGuard;

// activeTracker - turns request start / end on a connection into ConnState transitions.
pub(super) struct ActiveTracker {
    pub(super) n: std::sync::atomic::AtomicUsize,
    pub(super) serve: Arc<ServeCfg>,
    pub(super) idle: IdleHandle,
    pub(super) h2: bool,
    pub(super) tls: Option<TlsConnInfo>,
}

impl ActiveTracker {
// the `net.Conn` handed to ConnState: the deadline handle, except on HTTP/2 where only the TLS state is offered
    pub(super) fn notify(&self, state: ConnState) {
        match (&self.tls, self.h2) {
            (Some(tracker), true) => self.serve.state(tracker, state),
            _ => self.serve.state(&self.idle, state),
        }
    }

pub(super) fn begin(self: &Arc<Self>) -> ReqGuard {
        if self.n.fetch_add(1, Ordering::SeqCst) == 0 {
            self.notify(StateActive);
        }
        ReqGuard { tracker: self.clone() }
    }
}
