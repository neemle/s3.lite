use parking_lot::Mutex as PMutex;
use s3lite_time::Timestamp;
use s3lite_ctx::Ctx;
use crate::internal::grid::connection::{Connection, grid_log_if};
use crate::internal::grid::handlers::{RemoteErr, StreamHandler};
use crate::internal::grid::msg::{FLAG_EOF, FLAG_PAYLOAD_IS_ERR, Flags, Message, OP_ACK_MUX, OP_MUX_SERVER_MSG, PongMsg};
use std::sync::Arc;
use std::time::Duration;
use std::sync::atomic::{AtomicI64, Ordering};
use tokio::sync::mpsc;
use crate::internal::grid::panics::panic_text;
use anyhow::anyhow;

pub struct MuxServer {
    pub id: u64,
    pub last_ping: AtomicI64,
    pub send_seq: PMutex<u32>, // guarded by sendMu in Go
    pub recv_seq: PMutex<u32>,
    pub resp: Option<mpsc::Sender<Vec<u8>>>, // chan []byte
    pub base_flags: Flags,
    pub ctx: Ctx,
    pub cancel: Ctx, // context.CancelFunc
    pub parent: Arc<Connection>,
    pub send_mu: tokio::sync::Mutex<()>,
    pub out_block: PMutex<Option<mpsc::Sender<()>>>, // chan struct{}
    pub client_ping_interval: Duration,
}

impl MuxServer {
/// Go `m.cancel()` (context.CancelFunc field).
    pub fn cancel(&self) {
        (self.cancel).cancel();
    }

// sendResponses will send responses to the client.
    pub(crate) async fn send_responses(
        &self,
        mut to_send: mpsc::Receiver<Vec<u8>>,
        handler_err: Arc<PMutex<Option<RemoteErr>>>,
        mut out_block: mpsc::Receiver<()>,
    ) {
        loop {
            // Process outgoing message.
            let payload = tokio::select! {
                payload = to_send.recv() => payload,
                _ = self.ctx.cancelled() => {
                    return;
                }
            };
            tokio::select! {
                _ = self.ctx.cancelled() => {
                    return;
                }
                _ = out_block.recv() => {}
            }
            let mut msg = Message {
                mux_id: self.id,
                op: OP_MUX_SERVER_MSG,
                flags: self.base_flags,
                ..Default::default()
            };
            let Some(payload) = payload else {
                self.send_eof(msg, &handler_err);
                return;
            };
            msg.payload = Some(payload);
            msg.set_zero_payload_flag();
            self.send(msg);
        }
    }

// The handler is done: tell the client, with the error of the handler if it failed.
    fn send_eof(&self, mut msg: Message, handler_err: &PMutex<Option<RemoteErr>>) {
        let h_err = handler_err.lock().clone();
        msg.flags |= FLAG_EOF;
        if let Some(h_err) = h_err {
            msg.flags |= FLAG_PAYLOAD_IS_ERR;
            msg.payload = Some(h_err.0.as_bytes().to_vec());
        }
        msg.set_zero_payload_flag();
        self.send(msg);
    }

// handleRequests will handle the requests from the client and call the handler function.
    pub(crate) async fn handle_requests(
        &self,
        msg: Message,
        send: mpsc::Sender<Vec<u8>>,
        handler: StreamHandler,
    ) -> Option<RemoteErr> {
        let res = {
            use futures::FutureExt;
            let payload = msg.payload.clone().unwrap_or_default();
            let call = (handler.handle)(self.ctx.clone(), payload, send);
            std::panic::AssertUnwindSafe(call).catch_unwind().await
        };
        let handler_err = match res {
            // handlerErr is guarded by 'send' channel.
            Ok(value) => value,
            Err(panic_payload) => {
                let text = panic_text(panic_payload.as_ref());
                grid_log_if(&self.ctx.clone(), anyhow!("grid handler ({:?}) panic: {}", msg.handler, text));
                Some(RemoteErr(format!("handler panic: {text}")))
            }
        };
        handler_err
    }

// checkRemoteAlive will check if the remote is alive.
    pub(crate) async fn check_remote_alive(&self) {
        let mut ticker = tokio::time::interval(self.client_ping_interval);
        ticker.tick().await;
        loop {
            tokio::select! {
                _ = self.ctx.cancelled() => {
                    return;
                }
                _ = ticker.tick() => {
                    let lp = self.last_ping.load(Ordering::SeqCst);
                    let last = Duration::from_secs((Timestamp::now().timestamp() - lp).max(0) as u64);
                    if last > 4 * self.client_ping_interval {
                        grid_log_if(&self.ctx.clone(), anyhow!("canceling remote connection {} not seen for {:?}", self.parent.string(), last));
                        self.close();
                        return;
                    }
                }
            }
        }
    }

// checkSeq will check if sequence number is correct and increment it by 1.
    pub(crate) fn check_seq(&self, seq: u32) -> bool {
        let current = *self.recv_seq.lock();
        if seq != current {
            self.disconnect(&format!("receive sequence number mismatch. want {current}, got {seq}"));
            return false;
        }
        *self.recv_seq.lock() += 1;
        true
    }

// A message of the caller: streams take no input, so any message ends the mux.
    pub fn message(&self, msg: Message) {
        if !self.check_seq(msg.seq) {
            return;
        }
        self.disconnect("did not expect inbound message");
    }

pub(crate) fn unblock_send(&self, seq: u32) {
        if !self.check_seq(seq) {
            return;
        }
        // (nothing to release once the mux is closed)
        if let Some(sender) = self.out_block.lock().as_ref()
            && sender.try_send(()).is_err()
        {
            grid_log_if(&self.ctx.clone(), anyhow!("output unblocked overflow"));
        }
    }

pub(crate) fn ping(&self, seq: u32) -> PongMsg {
        if !self.check_seq(seq) {
            let message = format!("receive sequence number mismatch. want {}, got {}", *self.recv_seq.lock(), seq);
            return PongMsg { err: Some(message), ..Default::default() };
        }
        self.last_ping.store(Timestamp::now().timestamp(), Ordering::SeqCst);
        PongMsg::default()
    }

// disconnect ends the mux: the caller is told why and the mux is removed.
    pub fn disconnect(&self, reason: &str) {
        self.send(Message { op: OP_MUX_SERVER_MSG, mux_id: self.id, flags: FLAG_PAYLOAD_IS_ERR | FLAG_EOF, payload: Some(reason.as_bytes().to_vec()), ..Default::default() });
        // deleteMux is async (it queues the disconnect message); run it detached.
        let parent = self.parent.clone();
        let id = self.id;
        tokio::spawn(async move { parent.delete_mux(true, id).await });
    }

pub fn send(&self, mut msg: Message) {
        // m.sendMu.Lock() / defer m.sendMu.Unlock()
        let mut seq = self.send_seq.lock();
        msg.mux_id = self.id;
        msg.seq = *seq;
        *seq += 1;
        self.parent.queue_msg_sync(msg);
    }

pub fn close(&self) {
        (self.cancel).cancel();
        let mut ob = self.out_block.lock();
        if ob.is_some() {
            *ob = None; // xioutil.SafeClose(m.outBlock)
        }
    }
}
