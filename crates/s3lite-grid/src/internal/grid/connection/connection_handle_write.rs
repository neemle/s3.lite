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
use crate::internal::grid::connection::grid_log::{answer_request, grid_log_if, invalid_handler_text, marshal_ping_frame, unix_nano_now};
use crate::internal::grid::connection::conn_handle::ConnHandle;
use crate::internal::grid::connection::ws::ws;
use crate::internal::grid::connection::connection::Connection;
use crate::internal::grid::connection::constants::{STATE_CONNECTED, WRITE_BUFFER_SIZE};
use crate::internal::grid::connection::outgoing::Outgoing;
use crate::internal::grid::connection::write_loop_state::WriteLoopState;

impl Connection {
pub(super) async fn write_stream_loop<W: tokio::io::AsyncWrite + Unpin + Send>(
        self: &Arc<Self>,
        ctx: Ctx,
        connection: Arc<tokio::sync::Mutex<W>>,
        closer: ConnHandle,
    ) {
        let mut state = WriteLoopState::new(self.conn_mu.lock().conn_ping_interval);
        let mut receiver = self.out_queue_rx.lock().await;
        loop {
            let to_send = match self.next_outgoing(&mut state, &mut receiver, &ctx, &closer).await {
                Outgoing::Send(bytes) => bytes,
                Outgoing::Skip => continue,
                Outgoing::Stop => return,
            };
            let Some(to_send) = self.defer_to_queue(&mut state, to_send).await else {
                continue;
            };
            self.record_outgoing(&state, &to_send);
            if self.state() != STATE_CONNECTED {
                return;
            }
            if !self.flush_outgoing(&ctx, &connection, &mut state, to_send).await {
                return;
            }
        }
    }

pub(crate) async fn handle_msg(self: &Arc<Self>, ctx: &Ctx, message: Message, sub_id: Option<SubHandlerID>) {
        match message.op {
            OP_MUX_SERVER_MSG => self.handle_mux_server_msg(ctx, message).await,
            OP_RESPONSE => self.handle_response(message),
            OP_MUX_CLIENT_MSG => self.handle_mux_client_msg(ctx, message).await,
            OP_UNBLOCK_SRV_MUX => self.handle_unblock_srv_mux(message),
            OP_DISCONNECT_SERVER_MUX => self.handle_disconnect_server_mux(message),
            OP_DISCONNECT_CLIENT_MUX => self.handle_disconnect_client_mux(message),
            OP_PING => self.handle_ping(ctx, message).await,
            OP_PONG => self.handle_pong(ctx, message).await,
            OP_REQUEST => self.handle_request(ctx, message, sub_id).await,
            OP_ACK_MUX => self.handle_ack_mux(ctx, message).await,
            OP_CONNECT_MUX => self.handle_connect_mux(ctx, message, sub_id).await,
            OP_MUX_CONNECT_ERROR => self.handle_connect_mux_error(ctx, message),
            _ => {
                grid_log_if(ctx, anyhow!("unknown message type: {}", message.op));
            }
        }
    }

pub(crate) async fn handle_connect_mux(self: &Arc<Self>, ctx: &Ctx, message: Message, sub_id: Option<SubHandlerID>) {
        // Stateless stream:
        if message.flags & FLAG_STATELESS != Flags(0) {
            // Reject for now, so we can safely add it later.
            self.reject_mux(ctx, message, "Stateless streams not supported".to_string()).await;
            return;
        }
        // Stream:
        if sub_id.is_none() && !message.handler.valid() {
            self.reject_mux(ctx, message, "Invalid Handler".to_string()).await;
            return;
        }
        let Some(handler) = self.stream_handler(&message, &sub_id) else {
            let text = invalid_handler_text(&message, &sub_id);
            self.reject_mux(ctx, message, text).await;
            return;
        };

        // Start a new server handler if none exists.
        let _ = self
            .in_stream
            .load_or_compute(message.mux_id, || new_mux_stream(&ctx.clone(), message.clone(), self.clone(), (*handler).clone()));
    }

// handleConnectMuxError when mux connect was rejected.
    pub(crate) fn handle_connect_mux_error(&self, ctx: &Ctx, message: Message) {
        if let Some(mux_client) = self.outgoing.load(&message.mux_id) {
            let mut c_err = MuxConnectError::default();
            let result = c_err.unmarshal_msg(message.payload.as_deref().unwrap_or(&[])).map(|_| ());
            grid_log_if(ctx, result);
            mux_client.error(RemoteErr(c_err.error));
            return;
        }
        if let Some(payload) = message.payload {
            put_byte_buffer(payload);
        }
    }

pub(crate) async fn handle_ack_mux(&self, ctx: &Ctx, message: Message) {
        if let Some(payload) = message.payload {
            put_byte_buffer(payload);
        }
        let Some(mux_client) = self.outgoing.load(&message.mux_id) else {
            if message.flags & FLAG_EOF == Flags(0) {
                grid_log_if(ctx, self.queue_msg(Message { op: OP_DISCONNECT_CLIENT_MUX, mux_id: message.mux_id, ..Default::default() }, None).await);
            }
            return;
        };
        mux_client.ack(message.seq);
    }

pub(crate) async fn handle_request(self: &Arc<Self>, ctx: &Ctx, message: Message, sub_id: Option<SubHandlerID>) {
        if !message.handler.valid() {
            self.reject_mux(ctx, message, "Invalid Handler".to_string()).await;
            return;
        }
        // Singleshot message
        let Some(handler) = self.single_handler(&message, &sub_id) else {
            let text = invalid_handler_text(&message, &sub_id);
            self.reject_mux(ctx, message, text).await;
            return;
        };

        // TODO: This causes allocations, but escape analysis doesn't really show the cause.
        // If another faithful engineer wants to take a stab, feel free.
        tokio::spawn(answer_request(self.clone(), ctx.clone(), message, handler));
    }
}

impl Connection {
// Waits for the next message to write, or for the ping ticker, the context or the connection closer.
    pub(super) async fn next_outgoing(
        &self,
        state: &mut WriteLoopState,
        receiver: &mut mpsc::Receiver<Vec<u8>>,
        ctx: &Ctx,
        closer: &ConnHandle,
    ) -> Outgoing {
        tokio::select! {
            _ = ctx.cancelled() => Outgoing::Stop,
            _ = closer.close_ch.cancelled() => Outgoing::Stop,
            _ = state.ping.tick() => self.on_ping_tick(ctx, state.ping_intv, &mut state.ping_frame),
            received = receiver.recv() => {
                // the connection holds a sender of its own queue, so the queue does not end
                let bytes = received.expect("the connection holds a sender of its own queue");
                if bytes.is_empty() { Outgoing::Skip } else { Outgoing::Send(bytes) }
            },
        }
    }

// Decides what to do when the ping ticker fires.
    pub(super) fn on_ping_tick(&self, ctx: &Ctx, conn_ping_intv: Duration, ping_frame: &mut Message) -> Outgoing {
        let last_pong = self.last_pong.load(Ordering::SeqCst);
        if last_pong > 0 {
            let elapsed = Duration::from_nanos((unix_nano_now() - last_pong).max(0) as u64);
            if elapsed > conn_ping_intv * 2 {
                grid_log_if(ctx, anyhow!("host {} last pong too old ({:?}); disconnecting", self.remote_host, elapsed));
                return Outgoing::Stop;
            }
        }
        Outgoing::Send(marshal_ping_frame(ping_frame))
    }

// Holds a message back for merging while more are queued; hands it back when it has to be sent now.
    pub(super) async fn defer_to_queue(&self, state: &mut WriteLoopState, to_send: Vec<u8>) -> Option<Vec<u8>> {
        if state.queue.len() >= MAX_MERGE_MESSAGES || state.queue_size + to_send.len() >= WRITE_BUFFER_SIZE - 1024 {
            return Some(to_send);
        }
        if self.out_queue_len() == 0 {
            // Yield to allow more messages to fill.
            tokio::task::yield_now().await;
        }
        if self.out_queue_len() == 0 {
            return Some(to_send);
        }
        state.queue_size += to_send.len();
        state.queue.push(to_send);
        None
    }

pub(super) fn out_queue_len(&self) -> usize {
        self.out_queue_tx.max_capacity() - self.out_queue_tx.capacity()
    }

pub(super) fn record_outgoing(&self, state: &WriteLoopState, to_send: &[u8]) {
        self.out_messages.fetch_add((state.queue.len() + 1) as i64, Ordering::SeqCst);
        if let Some(f) = &self.outgoing_bytes {
            f((to_send.len() + state.queue_size) as i64);
        }
    }

// Writes `toSend` (merged with the queued messages, if any) to the connection; false when it is unusable.
    pub(super) async fn flush_outgoing<W: tokio::io::AsyncWrite + Unpin + Send>(
        &self,
        ctx: &Ctx,
        connection: &Arc<tokio::sync::Mutex<W>>,
        state: &mut WriteLoopState,
        mut to_send: Vec<u8>,
    ) -> bool {
        if state.queue.is_empty() {
            // Send single message without merging.
            state.wsw.write_message(&mut state.buf, self.side, ws::OP_BINARY, &mut to_send);
            put_byte_buffer(to_send);
            return self.write_buffer(ctx, connection, &mut state.buf).await;
        }

        // Merge entries and send
        state.queue.push(to_send);
        state.merge_queued();
        // Combine writes.
        // Consider avoiding buffer copy.
        state.wsw.write_message(&mut state.buf, self.side, ws::OP_BINARY, &mut state.merged);
        if state.merged.capacity() > WRITE_BUFFER_SIZE * 8 {
            // If we had to send an excessively large package, reset size.
            state.merged = Vec::with_capacity(WRITE_BUFFER_SIZE);
        }
        self.write_buffer(ctx, connection, &mut state.buf).await
    }

// Answers a mux connect or request with a muxConnectError.
    pub(super) async fn reject_mux(&self, ctx: &Ctx, message: Message, error: String) {
        grid_log_if(ctx, self.queue_msg(message, Some(&MuxConnectError { error })).await);
    }

pub(super) fn stream_handler(&self, message: &Message, sub_id: &Option<SubHandlerID>) -> Option<Arc<StreamHandler>> {
        match sub_id {
            None => self.handlers.read().streams[message.handler.0 as usize].clone(),
            Some(sub) => self.handlers.read().sub_streams.get(sub).cloned(),
        }
    }

pub(super) fn single_handler(&self, message: &Message, sub_id: &Option<SubHandlerID>) -> Option<SingleHandlerFn> {
        match sub_id {
            None => self.handlers.read().single[message.handler.0 as usize].clone(),
            Some(sub) => self.handlers.read().sub_single.get(sub).cloned(),
        }
    }

// True when the handler took longer than the deadline the request carried.
    pub(super) fn deadline_exceeded(&self, message: &Message, start: tokio::time::Instant) -> bool {
        message.deadline_ms > 0 && start.elapsed().as_millis() as i64 > message.deadline_ms as i64
    }
}
