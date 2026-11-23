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

pub struct HttpResponse {
    pub status: u16,
    pub header: Vec<(String, String)>,
}

impl HttpResponse {
pub fn status(status: u16) -> HttpResponse {
        HttpResponse { status, header: vec![] }
    }
}
