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
use crate::internal::grid::manager::upgrade_fn::UpgradeFn;

// "/minio/grid/lock/" + apiVersion

// ---------------------------------------------------------------------------
// net/http stand-ins used by Handler/AddToMux.
// TODO(port): replace with the real http server types (hyper/axum) incl. the websocket upgrade (ws.UpgradeHTTP).
// ---------------------------------------------------------------------------
pub struct HttpRequest {
    pub method: String,
    pub url: String,
    pub remote_addr: String,
    pub header: HashMap<String, String>,
    pub ctx: Ctx,
    pub proto_major: i32,
    pub proto_minor: i32,
    pub host: String,
    // Switches the connection to the websocket protocol (ws.UpgradeHTTP(req, w)): writes the 101 reply with the
    // given headers and resolves to the raw connection once the reply was sent. None when the server cannot hand
    // the connection over.
    pub upgrade: parking_lot::Mutex<Option<UpgradeFn>>,
}
