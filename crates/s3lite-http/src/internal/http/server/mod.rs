//! PORT OF go-src/internal/http/server.go (265 lines)

#![warn(unused_must_use)]

mod fallback;
pub(crate) mod surface;
mod upgrade;

mod constants;
mod server_serve;
mod conn_state;
mod conn_state_fn;
mod http_server;
mod serve_cfg;
mod served_conn;
mod rewind;
mod active_tracker;
mod req_guard;
mod conn_info;
mod resp_body;
mod guarded_body;
mod shared_incoming;
mod serve_fn;
mod server;

pub use constants::{DEFAULT_IDLE_TIMEOUT, DEFAULT_MAX_HEADER_BYTES, DEFAULT_READ_HEADER_TIMEOUT};
pub(crate) use server_serve::http_err_server_closed;
pub use server_serve::new_server;
pub use conn_state::ConnState;
pub(crate) use conn_state_fn::ConnStateFn;
pub use http_server::HttpServer;
pub(crate) use serve_fn::ServeFn;
pub use server::Server;
pub use crate::internal::http::server::fallback::Fallback;
pub use crate::internal::http::server::fallback::not_found_fallback;
pub use crate::internal::http::server::fallback::box_fallback;
pub use crate::internal::http::server::surface::ClaimFn;
pub use crate::internal::http::server::surface::ConnMeta;
pub use crate::internal::http::server::surface::Surface;
pub use crate::internal::http::server::surface::SurfaceGate;
pub use crate::internal::http::server::upgrade::UpgradedConn;
pub use crate::internal::http::server::upgrade::UpgradedIo;
pub use crate::internal::http::server::ConnState::*;

use constants::{H2_PREFACE};
use server_serve::{connection_service, drain_request_body, linger_close, rearm_read_deadline, serve_conn, sniff_h2c};
use serve_cfg::{ServeCfg};
use served_conn::{ServedConn};
use rewind::{Rewind};
use active_tracker::{ActiveTracker};
use req_guard::{ReqGuard};
use conn_info::{ConnInfo};
use resp_body::{RespBody};
use guarded_body::{GuardedBody};
use shared_incoming::{SharedIncoming};
