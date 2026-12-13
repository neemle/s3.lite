use s3lite_msgp as msgp;
use crate::pkg::net as xnet;
use crate::internal::grid::grid::{
    NetConn, read_all_into,
};
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use s3lite_ctx::Ctx;
use crate::internal::grid::msg::{Message, OP_MERGED};
use std::time::Duration;
use anyhow::anyhow;
use crate::internal::grid::panics::panic_text;
use tokio::io::AsyncWriteExt;
use crate::internal::grid::connection::grid_log::{err_disconnected, grid_log_if, log_read_error, log_unless_net_down};
use crate::internal::grid::connection::ConnHandle;
use crate::internal::grid::connection::ConnWriterRef;
use crate::internal::grid::connection::ws;
use crate::internal::grid::connection::wsutil;
use crate::internal::grid::connection::Connection;
use crate::internal::grid::connection::constants::{CONN_WRITE_TIMEOUT, READ_BUFFER_SIZE, STATE_CONNECTED, STATE_CONNECTION_ERROR, WRITE_BUFFER_SIZE};

use crate::internal::grid::connection::connection_lost::{AbortOnDrop, LostOnDrop};

impl Connection {
// handleMessages will handle incoming messages on conn.
    // the caller hands over the guard of reconnectMu.
    pub(crate) async fn handle_messages(
        self: &Arc<Self>,
        ctx: Ctx,
        connection: &mut NetConn,
        closer: ConnHandle,
        reconnect: tokio::sync::MutexGuard<'_, ()>,
    ) {
        self.update_state(STATE_CONNECTED);
        let ctx = ctx.child();
        let cancel = ctx.clone();
        // defer cancel(ErrDisconnected)

        // This will ensure that is something asks to disconnect and we are blocked on reads/writes
        // the connection will be closed and readers/writers will unblock.
        // The monitor belongs to these loops: it goes with them, also when this future is dropped. Left to itself it could
        // miss that they are gone, once a new connection has the state back to connected.
        let _monitor = {
            let c2 = self.clone();
            let cl2 = closer.clone();
            let cancel2 = cancel.clone();
            AbortOnDrop(tokio::spawn(async move { c2.monitor_state(cl2, cancel2).await }))
        };

        self.handle_msg_wg.add_entry(2);
        // c.reconnectMu.Unlock() (lock was taken by the caller)
        drop(reconnect);

        // Start reader and writer
        let (reader, wr) = tokio::io::split(connection);
        let wr = Arc::new(tokio::sync::Mutex::new(wr));
        let wr_ref: ConnWriterRef<'_> = wr.clone();
        tokio::join!(
            self.read_stream(ctx.clone(), reader, wr_ref, closer.clone()),
            self.write_stream(ctx.clone(), wr.clone(), closer.clone())
        );
        cancel.cancel_with_cause(Some(err_disconnected()));
    }

// readStream handles the read side of the connection.
    // It will read messages and send them to c.handleMsg.
    // If an error occurs the cancel function will be called and conn be closed.
    // The function will block until the connection is closed or an error occurs.
    pub(crate) async fn read_stream<'a, S: tokio::io::AsyncRead + Unpin + Send>(
        self: &Arc<Self>,
        ctx: Ctx,
        connection: S,
        ctrl_w: ConnWriterRef<'a>,
        closer: ConnHandle,
    ) {
        use futures::FutureExt;
        // Also when this future is dropped: the next adoption waits for it.
        let _done = self.handle_msg_wg.done_on_drop();
        let result = std::panic::AssertUnwindSafe(self.read_stream_loop(ctx.clone(), connection, ctrl_w, closer.clone())).catch_unwind().await;
        // defer
        if let Err(rec) = result {
            grid_log_if(&ctx, anyhow!("handleMessages: panic recovered: {}", panic_text(rec.as_ref())));
            // debug.PrintStack()
        }
        ctx.cancel_with_cause(Some(err_disconnected()));
        {
            let _l = self.conn_change_l.lock();
            if self.state.compare_exchange(STATE_CONNECTED, STATE_CONNECTION_ERROR, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
                self.conn_change.notify_waiters();
            }
        }
        closer.close();
    }

// readDataInto (closure in readStream)
    pub(super) async fn read_data_into(&self, ws_reader: &mut wsutil::Reader<'_>, mut destination: Vec<u8>, want: ws::OpCode) -> Result<Vec<u8>> {
        destination.truncate(0);
        loop {
            let hdr = ws_reader.next_frame().await?;
            if hdr.op_code.is_control() {
                // controlHandler(hdr, &wsReader)
                ws_reader.handle_control(hdr).await?;
                continue;
            }
            if hdr.op_code.0 & want.0 == 0 {
                ws_reader.discard().await?;
                continue;
            }
            if (destination.capacity() as i64) < hdr.length + 1 {
                // Reserve only a bounded amount up front: the announced length is the peer's claim, readAllInto grows with the data.
                destination = Vec::with_capacity(((hdr.length + (hdr.length >> 3)) as usize).min(ws::MAX_PREALLOC));
            }
            let mut length = hdr.length;
            if !hdr.fin {
                length = -1;
            }
            destination.truncate(0);
            return read_all_into(destination, ws_reader, length).await;
        }
    }

pub(super) async fn read_stream_loop<'a, S: tokio::io::AsyncRead + Unpin + Send + 'a>(self: &Arc<Self>, ctx: Ctx, connection: S, ctrl_w: ConnWriterRef<'a>, closer: ConnHandle) {
        let mut ws_reader = wsutil::Reader::new(connection, self.side, Some(ctrl_w));

        // Keep reusing the same buffer.
        let mut message: Vec<u8> = Vec::new();
        while self.state.load(Ordering::SeqCst) == STATE_CONNECTED {
            if message.capacity() > READ_BUFFER_SIZE * 4 {
                // Don't keep too much memory around.
                message = Vec::new();
            }

            let result = tokio::select! {
                _ = closer.close_ch.cancelled() => { return; }
                _ = ctx.cancelled() => { return; }
                result = self.read_data_into(&mut ws_reader, std::mem::take(&mut message), ws::OP_BINARY) => result,
            };
            let Ok(read) = result.inspect_err(|error| log_read_error(&ctx, error)) else {
                return;
            };
            message = read;

            if !self.handle_inbound(&ctx, &closer, &message).await {
                return;
            }
        }
    }

// Handles one received websocket message; false when the read loop has to stop. Handling waits too (the debug hold,
    // room on the outbound queue for an answer) and must not outlive the connection; `biased` does whatever needs no
    // waiting first.
    pub(super) async fn handle_inbound(self: &Arc<Self>, ctx: &Ctx, closer: &ConnHandle, message: &[u8]) -> bool {
        tokio::select! {
            biased;
            handled = self.handle_unheld(ctx, message) => handled,
            _ = closer.close_ch.cancelled() => false,
            _ = ctx.cancelled() => false,
        }
    }

// Handles the message once the debug hook lets it through.
    async fn handle_unheld(self: &Arc<Self>, ctx: &Ctx, message: &[u8]) -> bool {
        self.wait_unblocked().await;
        self.incoming_bytes.iter().for_each(|f| f(message.len() as i64));
        self.handle_received(ctx, message).await
    }

// Holds the reader back while the debug hook blocks incoming messages.
    pub(super) async fn wait_unblocked(&self) {
        let block = self.conn_mu.lock().block_messages.clone();
        let Some(mut block) = block else {
            return;
        };
        while !*block.borrow() {
            if block.changed().await.is_err() {
                break;
            }
        }
    }

// Parses and handles one received websocket message (merged or not); false when the read loop has to stop.
    pub(super) async fn handle_received(self: &Arc<Self>, ctx: &Ctx, msg: &[u8]) -> bool {
        // Parse the received message
        let mut message = Message::default();
        let Ok((sub_id, remain)) = message.parse(msg).inspect_err(|error| log_unless_net_down(ctx, "ws parse package", error)) else {
            return false;
        };
        if message.op != OP_MERGED {
            self.in_messages.fetch_add(1, Ordering::SeqCst);
            self.handle_msg(ctx, message, sub_id).await;
            return true;
        }
        self.handle_merged(ctx, message, remain).await
    }

// Handle merged messages: m.Seq messages, each a msgp bin in `remain`.
    pub(super) async fn handle_merged(self: &Arc<Self>, ctx: &Ctx, mut message: Message, mut remain: &[u8]) -> bool {
        let messages = message.seq as i64;
        self.in_messages.fetch_add(messages, Ordering::SeqCst);
        for _ in 0..messages {
            let read = msgp::read_bytes_zc(remain).inspect_err(|error| log_unless_net_down(ctx, "ws read merged", error));
            let Ok((next, rem)) = read else {
                return false;
            };
            remain = rem;

            message.payload = None;
            let Ok((sub_id, _)) = message.parse(next).inspect_err(|error| log_unless_net_down(ctx, "ws parse merged", error)) else {
                return false;
            };
            let mm = std::mem::take(&mut message);
            self.handle_msg(ctx, mm, sub_id).await;
        }
        true
    }

// writeStream handles the read side of the connection.
    // It will grab messages from c.outQueue and write them to the connection.
    // If an error occurs the cancel function will be called and conn be closed.
    // The function will block until the connection is closed or an error occurs.
    pub(crate) async fn write_stream(
        self: &Arc<Self>,
        ctx: Ctx,
        connection: ConnWriterRef<'_>,
        closer: ConnHandle,
    ) {
        use futures::FutureExt;
        let _done = self.handle_msg_wg.done_on_drop();
        let _lost = LostOnDrop { connection: self, ctx: ctx.clone(), closer: closer.clone() };
        let result = std::panic::AssertUnwindSafe(self.write_stream_loop(ctx.clone(), connection, closer.clone())).catch_unwind().await;
        // defer
        if let Err(rec) = result {
            grid_log_if(&ctx, anyhow!("handleMessages: panic recovered: {}", panic_text(rec.as_ref())));
            // debug.PrintStack()
        }
    }

// Helper to write everything in buf.
    // Return false if an error occurred and the connection is unusable.
    // Buffer will be reset empty when returning successfully.
    pub(super) async fn write_buffer(&self, ctx: &Ctx, connection: &ConnWriterRef<'_>, buffer: &mut Vec<u8>) -> bool {
        // The reference sets the write deadline (connWriteTimeout + 1s) at most once per second;
        // here every write is wrapped in a timeout.
        let result = tokio::time::timeout(CONN_WRITE_TIMEOUT + Duration::from_secs(1), async {
            let mut w = connection.lock().await;
            w.write_all(buffer).await
        })
        .await;
        let err: Option<Error> = match result {
            Ok(Ok(())) => None,
            Ok(Err(error)) => Some(error.into()),
            Err(_) => Some(anyhow!("i/o timeout")),
        };
        if let Some(err) = err {
            if !xnet::is_network_or_host_down(&err, true) {
                grid_log_if(ctx, anyhow!("ws write: {err}"));
            }
            return false;
        }
        if buffer.capacity() > WRITE_BUFFER_SIZE * 8 {
            // Reset buffer if it gets too big, so we don't keep it around.
            *buffer = Vec::new();
        }
        buffer.clear();
        true
    }
}
