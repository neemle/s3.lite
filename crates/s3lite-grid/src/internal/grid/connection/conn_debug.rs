use crate::internal::grid::grid::CLIENT_PING_INTERVAL;
use std::time::Duration;
use crate::internal::grid::connection::ConnHandle;
use crate::internal::grid::connection::CONN_PING_INTERVAL;

// State guarded by connMu.
pub(crate) struct ConnDebug {
    pub client_ping_interval: Duration,
    pub conn_ping_interval: Duration,
    pub debug_in_conn: Option<ConnHandle>,
    pub debug_out_conn: Option<ConnHandle>,
    pub block_messages: Option<tokio::sync::watch::Receiver<bool>>,
}

impl ConnDebug {
pub(super) fn new() -> Self {
        Self {
            client_ping_interval: CLIENT_PING_INTERVAL,
            conn_ping_interval: CONN_PING_INTERVAL,
            debug_in_conn: None,
            debug_out_conn: None,
            block_messages: None,
        }
    }
}
