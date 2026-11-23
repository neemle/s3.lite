use crate::internal::grid::handlers;
use crate::internal::grid::connection::{
    Connection, ConnectionParams, DebugArg, grid_log_if, grid_log_once_if, new_connection, ws,
    wsutil,
};
use crate::internal::grid::grid::{ConnDialer, NetConn, ValidateTokenFn};
use crate::internal::grid::msg::{ConnectReq, ConnectResp, HandlerID, Message, OP_CONNECT, OP_CONNECT_RESPONSE};
use crate::internal::grid::panics::panic_text;
use crate::internal::grid::wshandshake::{WsHandshakeError, ws_server_handshake, ws_server_response_headers};
use s3lite_ctx::Ctx;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use crate::internal::pubsub;
use futures::future::BoxFuture;
use crate::internal::grid::debug::DebugMsg;
use crate::internal::grid::errors::MuxProtoError;
use crate::internal::grid::handlers::{SingleHandlerFn, StreamHandler, make_sub_handler_id, make_zero_sub_handler_id};
use crate::internal::grid::manager::auth_fn::AuthFn;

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
