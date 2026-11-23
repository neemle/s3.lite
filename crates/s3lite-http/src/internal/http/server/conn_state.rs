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

// ConnState - stand-in for http.ConnState
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnState {
    StateNew,
    StateActive,
    StateIdle,
    StateHijacked,
    StateClosed,
}
