use crate::internal::grid::connection::Connection;
use s3lite_ctx::Ctx;
use tokio::sync::mpsc;

impl Connection {
// Non-blocking enqueue used while a muxClient lock is held (the reference blocks on the channel
// instead).
    // TODO(port): ordering is not guaranteed once the out queue is full.
    pub fn send_sync(&self, ctx: &Ctx, message: Vec<u8>) {
        if ctx.is_cancelled() {
            // Returning error here is too noisy.
            return;
        }
        if let Err(mpsc::error::TrySendError::Full(message)) = self.out_queue_tx.try_send(message) {
            let sender = self.out_queue_tx.clone();
            let ctx = ctx.clone();
            tokio::spawn(async move {
                tokio::select! {
                    _ = ctx.cancelled() => {}
                    _ = sender.send(message) => {}
                }
            });
        }
    }
}
