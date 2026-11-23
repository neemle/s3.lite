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
use crate::internal::grid::connection::grid_log::{drain_out_queue, err_disconnected, unix_nano_now, wait_until_true};
use crate::internal::grid::connection::conn_handle::ConnHandle;
use crate::internal::grid::connection::connection::Connection;
use crate::internal::grid::connection::state::State;
use crate::internal::grid::connection::constants::{STATE_CONNECTED, STATE_CONNECTION_ERROR, STATE_SHUTDOWN};

impl Connection {
pub(crate) async fn handle_incoming(self: &Arc<Self>, ctx: Ctx, connection: &mut NetConn, request: ConnectReq) -> Result<()> {
        let closer = ConnHandle::new();
        self.conn_mu.lock().debug_in_conn = Some(closer.clone());
        wait_until_true(self.block_connect.clone()).await; // Block until we are allowed to connect.
        self.check_incoming_peer()?;
        let msg = Message { op: OP_CONNECT_RESPONSE, ..Default::default() };

        let response = ConnectResp { id: *self.id.as_bytes(), accepted: true, ..Default::default() };
        let error = self.send_msg(connection, msg, Some(&response)).await;
        error?;
        // Signal that we are reconnected, update state and handle messages.
        self.adopt_remote(request.id).await;

        // Handle incoming messages until disconnect.
        self.handle_messages(ctx, connection, closer).await;
        Ok(())
    }

// The remote (looked up by the host it names) must be one that is supposed to be the client.
    pub(super) fn check_incoming_peer(&self) -> Result<()> {
        if self.should_connect() {
            return Err(anyhow!("grid: expected to be client side, not server side"));
        }
        Ok(())
    }
}

impl Connection {
// reconnected signals the connection has been reconnected.
    // It will close all active requests and streams.
    // caller *must* hold reconnectMu.
    pub(crate) async fn reconnected(self: &Arc<Self>) {
        self.update_state(STATE_CONNECTION_ERROR);
        self.reconnects.fetch_add(1, Ordering::SeqCst);

        // Drain the outQueue, so any blocked messages can be sent.
        // We keep the queue, but start draining it, if it gets full.
        let stop_draining = CancellationToken::new();
        let drain = tokio::spawn(drain_out_queue(self.clone(), stop_draining.clone()));
        // Close all active requests.
        self.outgoing.range(|_key, client| client.close());
        self.in_stream.range(|_key, value| value.close());

        self.in_stream.clear();
        self.outgoing.clear();

        // Wait for existing to exit
        self.handle_msg_wg.wait().await;

        // defer: stop draining
        stop_draining.cancel();
        let _ = drain.await;
    }

pub(crate) fn update_state(&self, state: State) {
        let _l = self.conn_change_l.lock();

        // We may have reads that aren't locked, so update atomically.
        let got_state = self.state.load(Ordering::SeqCst);
        if got_state == STATE_SHUTDOWN || got_state == state {
            return;
        }
        if state == STATE_CONNECTED {
            self.last_pong.store(unix_nano_now(), Ordering::SeqCst);
        }
        self.state.store(state, Ordering::SeqCst);
        self.conn_change.notify_waiters();
    }

// monitorState will monitor the state of the connection and close the net.Conn if it changes.
    pub(crate) async fn monitor_state(&self, closer: ConnHandle, cancel: Ctx) {
        loop {
            let notified = self.conn_change.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let new_state = self.state();
            if new_state != STATE_CONNECTED {
                closer.close();
                cancel.cancel_with_cause(Some(err_disconnected()));
                return;
            }
            // Unlock and wait for state change.
            notified.await;
        }
    }
}
