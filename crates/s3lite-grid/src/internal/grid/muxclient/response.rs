use crate::internal::grid::connection::{Connection, IntoErr, err_disconnected, grid_log_if, unix_nano_now};
use crate::internal::grid::handlers::{RemoteErr, SubHandlerID, is_remote_err};
use crate::internal::grid::msg::{
    FLAG_CR_CXXH3, FLAG_EOF, FLAG_SUBROUTE, Flags, HandlerID, Message, OP_CONNECT_MUX,
    OP_DISCONNECT_SERVER_MUX, OP_PING, OP_REQUEST, OP_UNBLOCK_SRV_MUX, PongMsg, encoded,
};
use s3lite_ctx::Ctx;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::time::Duration;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};
use tokio::sync::mpsc;
use crate::internal::grid::grid::ended_with;
use crate::internal::grid::stream::Stream;
use s3lite_types::cmd::byte_pool::{get_byte_buffer_cap, put_byte_buffer};
use crate::internal::grid::errors::MuxProtoError;
use anyhow::anyhow;

// Response is a response from the server.
pub struct Response {
    pub msg: Option<Vec<u8>>,
    pub err: Option<Error>,
}
