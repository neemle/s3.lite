use crate::internal::grid::grid::{ConnDialer, ValidateTokenFn};
use std::sync::Arc;
use std::time::Duration;
use crate::internal::pubsub;
use crate::internal::grid::manager::AuthFn;

// ManagerOptions are options for creating a new grid manager.
#[derive(Default)]
pub struct ManagerOptions {
    pub local: String,                                          // Local host name.
    pub hosts: Vec<String>,                                     // All hosts, including local in the grid.
    pub incoming: Option<Arc<dyn Fn(i64) + Send + Sync>>,       // Record incoming bytes.
    pub outgoing: Option<Arc<dyn Fn(i64) + Send + Sync>>,       // Record outgoing bytes.
    pub block_connect: Option<tokio::sync::watch::Receiver<bool>>, // If set, incoming and outgoing connections will be blocked until closed (value true).
    pub route_path: String,
    pub trace_to: Option<Arc<pubsub::PubSub<crate::admin_types::TraceInfo, crate::admin_types::TraceType>>>,
    pub dialer: Option<ConnDialer>,
    // Sign a token for the given audience.
    pub auth_fn: Option<AuthFn>,
    // Callbacks to validate incoming connections.
    pub auth_token: Option<ValidateTokenFn>,
    // Deadline of a single (non streaming) request whose context has none; None is defaultSingleRequestTimeout (60 s).
    pub single_request_timeout: Option<Duration>,
}
