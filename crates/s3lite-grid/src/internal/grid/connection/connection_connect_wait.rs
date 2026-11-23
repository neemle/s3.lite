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
use crate::internal::grid::connection::grid_log::{encode_frame, err_disconnected, grid_log_once_if, payload_buffer};
use crate::internal::grid::connection::conn_handle::ConnHandle;
use crate::internal::grid::connection::ws::ws;
use crate::internal::grid::connection::wsutil::wsutil;
use crate::internal::grid::connection::connection::Connection;
use crate::internal::grid::connection::constants::{CONN_WRITE_TIMEOUT, DEFAULT_DIAL_TIMEOUT, STATE_CONNECTED, STATE_CONNECTING, STATE_CONNECTION_ERROR, STATE_SHUTDOWN};

impl Connection {
// WaitForConnect will block until a connection has been established or
    // the context is canceled, in which case the context error is returned.
    pub async fn wait_for_connect(&self, ctx: Ctx) -> Result<()> {
        let res = self.wait_until_connected(ctx).await;
        res
    }

// (Go uses a goroutine + sync.Cond; here: Notify with enable-before-check.)
    pub(super) async fn wait_until_connected(&self, ctx: Ctx) -> Result<()> {
        loop {
            let notified = self.conn_change.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.state.load(Ordering::SeqCst) == STATE_CONNECTED {
                // Happy path.
                return Ok(());
            }
            tokio::select! {
                _ = ctx.cancelled() => {
                    return Err(ended_with(&ctx));
                }
                _ = &mut notified => {}
            }
        }
    }

/*
    var ErrDone = errors.New("done for now")

    var ErrRemoteRestart = errors.New("remote restarted")


    // Stateless connects to the remote handler and return all packets sent back.
    // If the remote is restarted will return ErrRemoteRestart.
    // If nil will be returned remote call sent EOF or ErrDone is returned by the callback.
    // If ErrDone is returned on cb nil will be returned.
    func (c *Connection) Stateless(ctx context.Context, h HandlerID, req []byte, cb func([]byte) error) error {
        ... (commented out in Go source)
    }
    */

    // shouldConnect returns a deterministic bool whether the local should initiate the connection.
    // It should be 50% chance of any host initiating the connection.
    pub fn should_connect(&self) -> bool {
        // The remote should have the opposite result.
        let h0 = xxhash_rust::xxh3::xxh3_64(format!("{}{}", self.local, self.remote_host).as_bytes());
        let h1 = xxhash_rust::xxh3::xxh3_64(format!("{}{}", self.remote_host, self.local).as_bytes());
        if h0 == h1 {
            return self.local < self.remote_host;
        }
        h0 < h1
    }

// A message of a context that has ended is dropped: returning an error would be too noisy.
    pub async fn send(&self, ctx: &Ctx, message: Vec<u8>) {
        tokio::select! {
            _ = ctx.cancelled() => {}
            _ = self.out_queue_tx.send(message) => {}
        }
    }

// queueMsgSync is queueMsg without a payload sender, for callers that cannot await.
    // Delivery to the out queue is non-blocking (see sendSync).
    pub(crate) fn queue_msg_sync(&self, mut msg: Message) {
        // Add baseflags.
        msg.flags.set(self.base_flags);
        // This cannot encode subroute.
        msg.flags.clear(FLAG_SUBROUTE);
        let destination = encode_frame(&msg);
        if let Some(payload) = msg.payload.take() {
            put_byte_buffer(payload);
        }
        self.send_sync(&self.ctx, destination);
    }

// queueMsg queues a message, with an optional payload.
    // sender should not reference msg.Payload
    pub async fn queue_msg(&self, mut msg: Message, payload: Option<&dyn Sender>) -> Result<()> {
        // Add baseflags.
        msg.flags.set(self.base_flags);
        // This cannot encode subroute.
        msg.flags.clear(FLAG_SUBROUTE);
        if let Some(payload) = payload {
            let mut pb = payload_buffer(&mut msg, payload.msgsize());
            pb.truncate(0);
            let result = payload.marshal_msg(pb);
            msg.op = payload.op();
            msg.payload = Some(result?);
        }
        let destination = encode_frame(&msg);
        // defer PutByteBuffer(msg.Payload)
        if let Some(payload) = msg.payload.take() {
            put_byte_buffer(payload);
        }
        self.send(&self.ctx, destination).await;
        Ok(())
    }

// sendMsg will send
    pub(crate) async fn send_msg(&self, connection: &mut NetConn, mut msg: Message, payload: Option<&dyn Sender>) -> Result<()> {
        if let Some(payload) = payload {
            let pb = payload_buffer(&mut msg, payload.msgsize());
            msg.payload = Some(encoded(payload, pb));
        }
        let destination = encode_frame(&msg);
        if let Some(payload) = msg.payload.take() {
            put_byte_buffer(payload); // defer PutByteBuffer(msg.Payload)
        }
        if let Some(f) = &self.outgoing_bytes {
            f(destination.len() as i64);
        }
        // conn.SetWriteDeadline(now + connWriteTimeout)
        match tokio::time::timeout(CONN_WRITE_TIMEOUT, wsutil::write_message(connection, self.side, ws::OP_BINARY, destination)).await {
            Ok(value) => value,
            Err(_) => Err(anyhow!("i/o timeout")),
        }
    }

pub async fn connect(self: &Arc<Self>) {
        self.update_state(STATE_CONNECTING);
        // Runs until the server is shut down.
        loop {
            if self.state() == STATE_SHUTDOWN {
                return;
            }
            let dial_started = tokio::time::Instant::now();
            let Some((mut connection, closer, response)) = self.dial_and_handshake(dial_started).await else {
                continue;
            };
            self.adopt_remote(response.id).await;
            // Handle messages...
            self.handle_messages(self.ctx.clone(), &mut connection, closer.clone()).await;
            // Reconnect unless we are shutting down (debug only).
            if self.state() == STATE_SHUTDOWN {
                closer.close();
                return;
            }
        }
    }

// Dials the remote and exchanges the connect messages; retries later (and returns None) when that fails.
    pub(super) async fn dial_and_handshake(&self, dial_started: tokio::time::Instant) -> Option<(NetConn, ConnHandle, ConnectResp)> {
        let connection = (self.dial)(self.ctx.clone(), self.remote_host.clone()).await;
        let mut connection = match connection {
            Ok(value) => value,
            Err(error) => {
                self.conn_mu.lock().debug_out_conn = None;
                self.connect_retry(dial_started, error).await;
                return None;
            }
        };
        let closer = ConnHandle::new();
        self.conn_mu.lock().debug_out_conn = Some(closer.clone());
        match self.connect_exchange(&mut connection).await {
            Ok(response) => Some((connection, closer, response)),
            Err(error) => {
                self.connect_retry(dial_started, error).await;
                None
            }
        }
    }

// Sends the connect message and returns the accepted response of the remote.
    pub(super) async fn connect_exchange(&self, connection: &mut NetConn) -> Result<ConnectResp> {
        // Send connect message.
        let message = Message { op: OP_CONNECT, ..Default::default() };
        let mut request = ConnectReq {
            host: self.local.clone(),
            id: *self.id.as_bytes(),
            time: SystemTime::now(),
            ..Default::default()
        };
        request.add_token(&self.auth_fn);
        self.send_msg(connection, message, Some(&request)).await?;
        // Wait for response
        let mut response = ConnectResp::default();
        if let Err(error) = self.receive(connection, &mut response).await {
            return Err(error);
        }
        if !response.accepted {
            return Err(anyhow!("connection rejected: {}", response.rejected_reason));
        }
        Ok(response)
    }

// Records the accepted remote; closes the requests of its previous incarnation.
    // Prevents other connections from connecting while we process (reconnectMu is released by handleMessages).
    pub(super) async fn adopt_remote(self: &Arc<Self>, id: [u8; 16]) {
        let now = SystemTime::now();
        *self.last_connect.lock() = Some(now);
        std::mem::forget(self.reconnect_mu.lock());
        let remote_uuid = uuid::Uuid::from_bytes(id);
        if self.remote_id.lock().is_some() {
            self.reconnected().await;
        }
        *self.remote_id.lock() = Some(remote_uuid);
    }

// retry := func(err error) {...} from connect()
    pub(super) async fn connect_retry(&self, dial_started: tokio::time::Instant, err: Error) {
        let sleep = DEFAULT_DIAL_TIMEOUT + Duration::from_nanos(rand::random::<u64>() % (DEFAULT_DIAL_TIMEOUT.as_nanos() as u64));
        let next = dial_started + sleep / 2;
        let sleep = std::cmp::max(next.saturating_duration_since(tokio::time::Instant::now()), Duration::ZERO);
        let got_state = self.state();
        if got_state == STATE_SHUTDOWN {
            return;
        }
        if got_state != STATE_CONNECTING {
            // Don't print error on first attempt, and after that only once per hour.
            let sleep_text = s3lite_time::duration_string(Duration::from_millis(sleep.as_secs_f64().mul_add(1000.0, 0.5) as u64));
            let err_type = crate::internal::http::go_err_type(&err);
            grid_log_once_if(&self.ctx, anyhow!("grid: {} re-connecting to {}: {} ({}) Sleeping {} ({})", self.local, self.remote_host, err, err_type, sleep_text, got_state), &self.remote_host);
        }
        self.update_state(STATE_CONNECTION_ERROR);
        tokio::time::sleep(sleep).await;
    }

pub(crate) fn disconnected(&self) {
        self.outgoing.range(|_key, client| client.cancel_fn.cancel_with_cause(Some(err_disconnected())));
        self.outgoing.clear();
        self.in_stream.range(|_key, client| client.cancel());
        self.in_stream.clear();
    }

pub(crate) async fn receive(&self, connection: &mut NetConn, receiver: &mut dyn Receiver) -> Result<()> {
        let (bytes, op) = wsutil::read_data(connection, self.side).await?;
        if op != ws::OP_BINARY {
            return Err(anyhow!("unexpected connect response type {op:?}"));
        }
        if let Some(f) = &self.incoming_bytes {
            f(bytes.len() as i64);
        }

        let mut message = Message::default();
        message.parse(&bytes)?;
        if message.op != receiver.op() {
            return Err(anyhow!("unexpected response OP, want {}, got {}", receiver.op(), message.op));
        }
        receiver.unmarshal_msg(message.payload.as_deref().unwrap_or(&[]))?;
        Ok(())
    }
}
