use s3lite_msgp as msgp;
use crate::pkg::net as xnet;
use crate::internal::grid::grid::{
    CLIENT_PING_INTERVAL, ConnDialer, DEFAULT_SINGLE_REQUEST_TIMEOUT, ERR_DISCONNECTED,
    MAX_MERGE_MESSAGES, NetConn, ended_with, get_deadline, read_all_into,
};
use crate::prelude::{Error, Result};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU32, AtomicU64, Ordering};
use tokio_util::sync::CancellationToken;
use s3lite_ctx::Ctx;
use crate::internal::grid::handlers::{
    GridCtxError, RemoteErr, Requester, SingleHandlerFn, StreamHandler, Streamer, SubHandlerID,
    make_sub_handler_id, make_zero_sub_handler_id, new_remote_err_string,
};
use crate::internal::grid::manager::AuthFn;
use crate::internal::grid::msg::{
    ConnectReq, ConnectResp, FLAG_CR_CXXH3, FLAG_EOF, FLAG_PAYLOAD_IS_ERR, FLAG_STATELESS,
    FLAG_SUBROUTE, Flags, HandlerID, Message, MuxConnectError, OP_ACK_MUX, OP_CONNECT,
    OP_CONNECT_MUX, OP_CONNECT_RESPONSE, OP_DISCONNECT_CLIENT_MUX, OP_DISCONNECT_SERVER_MUX,
    OP_MERGED, OP_MUX_CLIENT_MSG, OP_MUX_CONNECT_ERROR, OP_MUX_SERVER_MSG, OP_PING, OP_PONG,
    OP_REQUEST, OP_RESPONSE, OP_UNBLOCK_SRV_MUX, Op, PingMsg, PongMsg, Receiver, Sender, encoded,
};
use crate::internal::grid::muxclient::{MuxClient, Response, new_mux_client};
use crate::internal::grid::muxserver::{MuxServer, new_mux_stream};
use crate::internal::grid::trace::Tracer;
use std::time::{Duration, SystemTime};
use crate::internal::{logger, pubsub};
use futures::future::BoxFuture;
use tokio::sync::mpsc;
use crate::internal::grid::errors::MuxProtoError;
use crate::internal::grid::stream::Stream;
use anyhow::anyhow;
use s3lite_types::cmd::byte_pool::{get_byte_buffer, get_byte_buffer_cap, put_byte_buffer};
use crate::internal::grid::connection::msgp;
use crate::internal::grid::panics::panic_text;
use tokio::io::AsyncWriteExt;
use crate::internal::grid::debug::{
    DEBUG_BLOCK_INBOUND_MESSAGES, DEBUG_KILL_INBOUND, DEBUG_KILL_OUTBOUND,
    DEBUG_SET_CLIENT_PING_DURATION, DEBUG_SET_CONN_PING_DURATION, DEBUG_SHUTDOWN, DebugMsg,
};
use crate::internal::grid::connection::wait_group::WaitGroup;
use crate::internal::grid::connection::connection::Connection;
use crate::internal::grid::connection::constants::STATE_UNCONNECTED;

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
    // held across handleMessages hand-off: use raw lock/force_unlock.
    pub reconnect_mu: parking_lot::Mutex<()>,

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

    // weak self reference (Go has pointer identity for free)
    pub me: std::sync::Weak<Connection>,
}

impl Default for ConnRuntime {
    fn default() -> Self {
        Self {
            next_id: AtomicU64::new(0),
            last_pong: AtomicI64::new(0),
            state: AtomicU32::new(STATE_UNCONNECTED),
            remote_id: parking_lot::Mutex::new(None),
            reconnect_mu: parking_lot::Mutex::new(()),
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
        }
    }
}
