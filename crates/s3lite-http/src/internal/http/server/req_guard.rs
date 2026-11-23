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
use crate::internal::http::server::active_tracker::ActiveTracker;

// reqGuard - alive from the moment a request is handed to a service until its response is completely written.
pub(super) struct ReqGuard {
    pub(super) tracker: Arc<ActiveTracker>,
}

impl Drop for ReqGuard {
    fn drop(&mut self) {
        if self.tracker.n.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.tracker.notify(StateIdle);
        }
    }
}
