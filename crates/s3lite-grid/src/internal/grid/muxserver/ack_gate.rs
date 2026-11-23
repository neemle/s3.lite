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

// Opens once the mux ack is sent (sync.WaitGroup): the handler tasks of a stream wait for it.
#[derive(Clone)]
pub(super) struct AckGate {
    pub(super) notify: Arc<tokio::sync::Notify>,
    pub(super) done: Arc<std::sync::atomic::AtomicBool>,
}

impl AckGate {
pub(super) fn new() -> Self {
        Self { notify: Arc::new(tokio::sync::Notify::new()), done: Arc::new(std::sync::atomic::AtomicBool::new(false)) }
    }

pub(super) fn open(&self) {
        self.done.store(true, Ordering::SeqCst);
        self.notify.notify_waiters();
    }

// wg.Wait()
    pub(super) async fn wait(&self) {
        loop {
            let n = self.notify.notified();
            if self.done.load(Ordering::SeqCst) {
                return;
            }
            n.await;
        }
    }
}
