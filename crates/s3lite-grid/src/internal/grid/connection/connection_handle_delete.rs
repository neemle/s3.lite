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
use crate::internal::grid::connection::grid_log::{duration_arg, grid_log_if, unix_nano_now};
use crate::internal::grid::connection::connection::Connection;
use crate::internal::grid::connection::state::State;
use crate::internal::grid::connection::constants::{STATE_CONNECTED, STATE_SHUTDOWN};
use crate::internal::grid::connection::debug_arg::DebugArg;

impl Connection {
pub(crate) async fn handle_pong(&self, ctx: &Ctx, mut message: Message) {
        let mut pong = PongMsg::default();
        let error = pong.unmarshal_msg(message.payload.as_deref().unwrap_or(&[])).map(|_| ());
        if let Some(payload) = message.payload.take() {
            put_byte_buffer(payload);
        }
        message.payload = None;

        if message.mux_id == 0 {
            self.last_pong.store(unix_nano_now(), Ordering::SeqCst);
            let since = SystemTime::now().duration_since(pong.time).unwrap_or(Duration::ZERO);
            self.last_ping_dur.store(since.as_nanos() as i64, Ordering::SeqCst);
            return;
        }
        grid_log_if(ctx, error);
        match self.outgoing.load(&message.mux_id) { Some(mux_client) => {
            mux_client.pong(pong);
        } _ => {
            // We don't care if the client was removed in the meantime,
            // but we send a disconnect message to the server just in case.
            grid_log_if(ctx, self.queue_msg(Message { op: OP_DISCONNECT_CLIENT_MUX, mux_id: message.mux_id, ..Default::default() }, None).await);
        }}
    }

pub(crate) async fn handle_ping(&self, ctx: &Ctx, message: Message) {
        let mut ping = PingMsg::default();
        if message.payload.as_ref().map(std::vec::Vec::len).unwrap_or(0) > 0 {
            let result = ping.unmarshal_msg(message.payload.as_deref().unwrap()).map(|_| ());
            if let Err(error) = result {
                grid_log_if(ctx, error);
            }
        }
        // c.queueMsg will reuse m.Payload

        if message.mux_id == 0 {
            grid_log_if(ctx, self.queue_msg(message, Some(&PongMsg { time: ping.time, ..Default::default() })).await);
            return;
        }
        // Single calls do not support pinging.
        match self.in_stream.load(&message.mux_id) { Some(mux_server) => {
            let mut pong = mux_server.ping(message.seq);
            pong.time = ping.time;
            grid_log_if(ctx, self.queue_msg(message, Some(&pong)).await);
        } _ => {
            let pong = PongMsg { not_found: true, time: ping.time, ..Default::default() };
            grid_log_if(ctx, self.queue_msg(message, Some(&pong)).await);
        }}
    }

pub(crate) fn handle_disconnect_client_mux(&self, message: Message) {
        if let Some(mux_client) = self.outgoing.load(&message.mux_id) {
            if message.flags & FLAG_PAYLOAD_IS_ERR != Flags(0) {
                mux_client.error(RemoteErr(String::from_utf8_lossy(message.payload.as_deref().unwrap_or(&[])).to_string()));
            } else {
                mux_client.error(ERR_DISCONNECTED.clone());
            }
            return;
        }
        if let Some(payload) = message.payload {
            put_byte_buffer(payload);
        }
    }

pub(crate) fn handle_disconnect_server_mux(&self, mut message: Message) {
        if let Some(payload) = message.payload.take() {
            put_byte_buffer(payload);
        }
        message.payload = None;
        if let Some(mux_server) = self.in_stream.load(&message.mux_id) {
            mux_server.close();
        }
    }

pub(crate) fn handle_unblock_srv_mux(&self, mut message: Message) {
        if let Some(payload) = message.payload.take() {
            put_byte_buffer(payload);
        }
        message.payload = None;
        if let Some(mux_server) = self.in_stream.load(&message.mux_id) {
            mux_server.unblock_send(message.seq);
            return;
        }
        // We can expect to receive unblocks for closed muxes
    }

pub(crate) async fn handle_mux_client_msg(&self, ctx: &Ctx, mut message: Message) {
        let Some(mux_server) = self.in_stream.load(&message.mux_id) else {
            grid_log_if(ctx, self.queue_msg(Message { op: OP_DISCONNECT_CLIENT_MUX, mux_id: message.mux_id, ..Default::default() }, None).await);
            if let Some(payload) = message.payload.take() {
                put_byte_buffer(payload);
            }
            return;
        };
        mux_server.message(message);
    }

pub(crate) fn handle_response(&self, mut message: Message) {
        let Some(mux_client) = self.outgoing.load(&message.mux_id) else {
            if let Some(payload) = message.payload.take() {
                put_byte_buffer(payload);
            }
            return;
        };
        if message.flags & FLAG_PAYLOAD_IS_ERR != Flags(0) {
            mux_client.response(message.seq, Response { msg: None, err: Some(Error::from(RemoteErr(String::from_utf8_lossy(message.payload.as_deref().unwrap_or(&[])).to_string()))) });
            if let Some(payload) = message.payload.take() {
                put_byte_buffer(payload);
            }
        } else {
            mux_client.response(message.seq, Response { msg: message.payload.take(), err: None });
        }
        mux_client.close();
    }

pub(crate) async fn handle_mux_server_msg(&self, ctx: &Ctx, mut message: Message) {
        let Some(mux_client) = self.outgoing.load(&message.mux_id) else {
            if message.flags & FLAG_EOF == Flags(0) {
                grid_log_if(ctx, self.queue_msg(Message { op: OP_DISCONNECT_CLIENT_MUX, mux_id: message.mux_id, ..Default::default() }, None).await);
            }
            if let Some(payload) = message.payload.take() {
                put_byte_buffer(payload);
            }
            return;
        };
        if message.flags & FLAG_PAYLOAD_IS_ERR != Flags(0) {
            self.fail_outgoing_mux(&mux_client, &mut message);
            return;
        }
        // Return payload.
        if message.payload.is_some() {
            mux_client.response(message.seq, Response { msg: message.payload.take(), err: None });
        }
        // Close when EOF.
        if message.flags & FLAG_EOF != Flags(0) {
            self.close_outgoing_mux_on_eof(&mux_client, message.mux_id);
        }
    }

// The server answered with an error: hand it to the waiting caller and drop the mux.
    pub(super) fn fail_outgoing_mux(&self, mux_client: &Arc<MuxClient>, message: &mut Message) {
        let rerr = RemoteErr(String::from_utf8_lossy(message.payload.as_deref().unwrap_or(&[])).to_string());
        mux_client.response(message.seq, Response { msg: None, err: Some(Error::from(rerr.clone())) });
        mux_client.cancel_fn.cancel_with_cause(Some(Error::from(rerr)));
        if let Some(payload) = message.payload.take() {
            put_byte_buffer(payload);
        }
        mux_client.close();
        self.outgoing.delete(&message.mux_id);
    }

pub(super) fn close_outgoing_mux_on_eof(&self, mux_client: &Arc<MuxClient>, mux_id: u64) {
        // We must obtain the lock before closing
        // Otherwise others may pick up the error before close is called.
        {
            let mut state = mux_client.resp_mu.lock();
            mux_client.close_locked(&mut state);
        }
        self.outgoing.delete(&mux_id);
    }

pub(crate) async fn delete_mux(&self, incoming: bool, mux_id: u64) {
        if incoming {
            self.delete_incoming_mux(mux_id).await;
        } else {
            self.delete_outgoing_mux(mux_id).await;
        }
    }

pub(super) async fn delete_incoming_mux(&self, mux_id: u64) {
        let (mux_server, loaded) = self.in_stream.load_and_delete(&mux_id);
        let Some(mux_server) = mux_server.filter(|_| loaded) else {
            return;
        };
        self.queue_mux_op(&self.ctx, OP_DISCONNECT_CLIENT_MUX, mux_id).await;
        mux_server.close();
    }

// Queues a message without payload for the mux; failing to is logged.
    pub(super) async fn queue_mux_op(&self, ctx: &Ctx, op: Op, mux_id: u64) {
        grid_log_if(ctx, self.queue_msg(Message { op: op, mux_id: mux_id, ..Default::default() }, None).await);
    }

pub(super) async fn delete_outgoing_mux(&self, mux_id: u64) {
        let (mux_client, loaded) = self.outgoing.load_and_delete(&mux_id);
        let Some(mux_client) = mux_client.filter(|_| loaded) else {
            return;
        };
        mux_client.close();
        self.queue_mux_op(&self.ctx, OP_DISCONNECT_SERVER_MUX, mux_id).await;
    }

// State returns the current connection status.
    pub fn state(&self) -> State {
        self.state.load(Ordering::SeqCst)
    }

// Stats returns the current connection stats.
    pub fn stats(&self) -> crate::admin_types::RPCMetrics {
        let connection = i32::from(self.state() == STATE_CONNECTED);
        let last_conn = (*self.last_connect.lock()).unwrap_or(SystemTime::UNIX_EPOCH);
        let ping_ms = self.last_ping_dur.load(Ordering::SeqCst) as f64 / 1_000_000f64;
        let last_pong = self.last_pong.load(Ordering::SeqCst);
        let mut metrics = crate::admin_types::RPCMetrics {
            collected_at: SystemTime::now(),
            connected: connection,
            disconnected: 1 - connection,
            incoming_streams: self.in_stream.size() as i64,
            outgoing_streams: self.outgoing.size() as i64,
            incoming_bytes: self.in_bytes.load(Ordering::SeqCst),
            outgoing_bytes: self.out_bytes.load(Ordering::SeqCst),
            incoming_messages: self.in_messages.load(Ordering::SeqCst),
            outgoing_messages: self.out_messages.load(Ordering::SeqCst),
            out_queue: self.out_queue_len() as i64,
            last_pong_time: SystemTime::UNIX_EPOCH + Duration::from_nanos(last_pong.max(0) as u64),
            last_connect_time: last_conn,
            reconnect_count: self.reconnects.load(Ordering::SeqCst) as i64,
            last_ping_ms: ping_ms,
            max_ping_dur_ms: ping_ms,
            ..Default::default()
        };
        metrics.by_destination = HashMap::from([(self.remote_host.clone(), metrics.clone())]);
        metrics
    }

pub fn debug_msg(&self, debug_message: DebugMsg, args: &[DebugArg]) {

        match debug_message {
            DEBUG_SHUTDOWN => {
                self.update_state(STATE_SHUTDOWN);
            }
            DEBUG_KILL_INBOUND => self.debug_kill_conn(true),
            DEBUG_KILL_OUTBOUND => self.debug_kill_conn(false),
            DEBUG_SET_CONN_PING_DURATION => self.debug_set_conn_ping(args),
            DEBUG_SET_CLIENT_PING_DURATION => {
                self.conn_mu.lock().client_ping_interval = duration_arg(args);
            }
            DEBUG_BLOCK_INBOUND_MESSAGES => {
                let mut connection_state = self.conn_mu.lock();
                if let Some(DebugArg::Chan(channel)) = args.first() {
                    connection_state.block_messages = Some(channel.clone());
                }
            }
            _ => {}
        }
    }
}
