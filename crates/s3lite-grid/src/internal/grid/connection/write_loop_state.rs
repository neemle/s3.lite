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
use crate::internal::grid::connection::ws::ws;
use crate::internal::grid::connection::constants::WRITE_BUFFER_SIZE;
use crate::internal::grid::connection::ws_writer::WsWriter;

// State the write loop keeps between iterations.
pub(super) struct WriteLoopState {
    // defer ping.Stop() => dropped
    pub(super) ping: tokio::time::Interval,
    pub(super) ping_intv: Duration,
    pub(super) ping_frame: Message,
    pub(super) queue: Vec<Vec<u8>>,
    pub(super) queue_size: usize,
    pub(super) buf: Vec<u8>,
    pub(super) wsw: WsWriter,
    // Merge buffer to keep between calls
    pub(super) merged: Vec<u8>,
}

impl WriteLoopState {
pub(super) fn new(ping_intv: Duration) -> Self {
        Self {
            ping: tokio::time::interval_at(tokio::time::Instant::now() + ping_intv, ping_intv),
            ping_intv,
            ping_frame: Message {
                op: OP_PING,
                deadline_ms: ping_intv.as_millis() as u32,
                payload: Some(vec![0u8; PingMsg::default().msgsize()]),
                ..Default::default()
            },
            queue: Vec::with_capacity(MAX_MERGE_MESSAGES),
            queue_size: 0,
            buf: Vec::new(),
            wsw: WsWriter { tmp: [0u8; ws::MAX_HEADER_SIZE] },
            merged: Vec::with_capacity(WRITE_BUFFER_SIZE),
        }
    }

// Packs the queued messages into one OpMerged message in `merged`.
    pub(super) fn merge_queued(&mut self) {
        self.merged.truncate(0);
        let message = Message { op: OP_MERGED, seq: self.queue.len() as u32, ..Default::default() };
        self.merged = encoded(&message, std::mem::take(&mut self.merged));
        // Append as byte slices.
        for queued in self.queue.drain(..) {
            self.merged = msgp::append_bytes(std::mem::take(&mut self.merged), &queued);
            put_byte_buffer(queued);
        }
        self.queue_size = 0;
    }
}
