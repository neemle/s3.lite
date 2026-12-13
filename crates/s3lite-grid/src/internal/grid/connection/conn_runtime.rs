use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU32, AtomicU64};
use std::time::SystemTime;
use crate::internal::grid::connection::WaitGroup;
use crate::internal::grid::connection::Connection;
use crate::internal::grid::connection::STATE_UNCONNECTED;
use crate::internal::grid::connection::OutBacklog;

// The part of a Connection that starts out idle.
pub struct ConnRuntime {
    // NextID is the next ID that can be used (atomic).
    pub next_id: AtomicU64,

    // LastPong is last pong time (atomic)
    // Only valid when StateConnected.
    pub last_pong: AtomicI64,

    // State of the connection (atomic)
    pub state: AtomicU32,

    // Remote uuid, if we have been connected.
    pub remote_id: parking_lot::Mutex<Option<uuid::Uuid>>,
    // held while a new incarnation of the remote is adopted, across awaits, so it has to be an async lock
    pub reconnect_mu: tokio::sync::Mutex<()>,

    pub handle_msg_wg: WaitGroup,

    // connChange will be signaled whenever State has been updated, or at regular intervals.
    // Holding the lock allows safe reads of State, and guarantees that changes will be detected.
    pub conn_change: tokio::sync::Notify,
    pub conn_change_l: parking_lot::Mutex<()>,

    pub out_bytes: Arc<AtomicI64>,
    pub in_bytes: Arc<AtomicI64>,
    pub in_messages: AtomicI64,
    pub out_messages: AtomicI64,
    pub reconnects: AtomicI64,
    pub last_connect: parking_lot::Mutex<Option<SystemTime>>,
    pub last_ping_dur: AtomicI64,

    // For testing only

    // weak self reference (the reference has pointer identity for free)
    pub me: std::sync::Weak<Connection>,

    pub(crate) backlog: OutBacklog,
}

impl Default for ConnRuntime {
    fn default() -> Self {
        Self {
            next_id: AtomicU64::new(0),
            last_pong: AtomicI64::new(0),
            state: AtomicU32::new(STATE_UNCONNECTED),
            remote_id: parking_lot::Mutex::new(None),
            reconnect_mu: tokio::sync::Mutex::new(()),
            handle_msg_wg: WaitGroup::default(),
            conn_change: tokio::sync::Notify::new(),
            conn_change_l: parking_lot::Mutex::new(()),
            out_bytes: Arc::new(AtomicI64::new(0)),
            in_bytes: Arc::new(AtomicI64::new(0)),
            in_messages: AtomicI64::new(0),
            out_messages: AtomicI64::new(0),
            reconnects: AtomicI64::new(0),
            last_connect: parking_lot::Mutex::new(None),
            last_ping_dur: AtomicI64::new(0),
            me: std::sync::Weak::new(),
            backlog: OutBacklog::default(),
        }
    }
}
