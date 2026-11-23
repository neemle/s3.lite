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
use crate::internal::grid::connection::encode_frame::encode_frame_length;
use crate::internal::grid::connection::ws::ws;

// wsWriter writes websocket messages.
pub(crate) struct WsWriter {
    pub tmp: [u8; ws::MAX_HEADER_SIZE],
}

impl WsWriter {
// writeMessage writes a message to w without allocations.
    pub fn write_message(&mut self, w: &mut Vec<u8>, state: ws::State, op: ws::OpCode, frame_payload: &mut [u8]) {
        let fin = true;
        let frame: ws::Frame;
        if state.client_side() {
            // We do not need to copy the payload, since we own it.
            let payload = frame_payload;

            let f = ws::new_frame(op, fin, payload);
            frame = ws::mask_frame_in_place(f);
        } else {
            frame = ws::new_frame(op, fin, frame_payload);
        }

        self.write_frame(w, frame);
    }

// writeFrame writes frame binary representation into w.
    pub(crate) fn write_frame(&mut self, w: &mut Vec<u8>, f: ws::Frame) {
        const BIT0: u8 = 0x80;

        let bytes = &mut self.tmp[..];
        bytes.fill(0); // (Go keeps tmp between calls; header bytes are always fully re-assigned below)
        if f.header.fin {
            bytes[0] |= BIT0;
        }
        bytes[0] |= f.header.rsv << 4;
        bytes[0] |= f.header.op_code.0;

        let mut n = encode_frame_length(bytes, f.header.length);

        if f.header.masked {
            bytes[1] |= BIT0;
            bytes[n..n + 4].copy_from_slice(&f.header.mask);
            n += 4;
        }

        w.extend_from_slice(&bytes[..n]);

        w.extend_from_slice(f.payload);
    }
}
