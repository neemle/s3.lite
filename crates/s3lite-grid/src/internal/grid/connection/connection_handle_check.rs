use crate::internal::grid::grid::NetConn;
use crate::prelude::Result;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use tokio_util::sync::CancellationToken;
use s3lite_ctx::Ctx;
use crate::internal::grid::msg::{
    ConnectReq, ConnectResp, Message, OP_CONNECT_RESPONSE,
};
use anyhow::anyhow;
use crate::internal::grid::connection::grid_log::{drain_out_queue, err_disconnected, unix_nano_now, wait_until_true};
use crate::internal::grid::connection::ConnHandle;
use crate::internal::grid::connection::Connection;
use crate::internal::grid::connection::State;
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
        let reconnect = self.adopt_remote(request.id).await;

        // Handle incoming messages until disconnect.
        self.handle_messages(ctx, connection, closer, reconnect).await;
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
        // The drainer stops with this adoption, also when it is dropped while waiting below.
        let stop_on_exit = stop_draining.drop_guard();
        // Close all active requests.
        self.outgoing.range(|_key, client| {
            // The call is cut short, as when the connection is lost: its context ends with that cause before the client
            // closes, or its stream would end like one the server finished.
            client.cancel_fn.cancel_with_cause(Some(err_disconnected()));
            client.close();
        });
        self.in_stream.range(|_key, value| value.close());

        self.in_stream.clear();
        self.outgoing.clear();

        // Wait for existing to exit
        self.handle_msg_wg.wait().await;

        // defer: stop draining
        drop(stop_on_exit);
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
