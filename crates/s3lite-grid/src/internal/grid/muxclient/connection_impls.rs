use crate::internal::grid::connection::Connection;
use s3lite_ctx::Ctx;

impl Connection {
// Non-blocking enqueue used while a muxClient lock is held (the reference blocks on the channel
// instead).
    pub fn send_sync(&self, ctx: &Ctx, message: Vec<u8>) {
        if ctx.is_cancelled() {
            // Returning error here is too noisy.
            return;
        }
        self.backlog.enqueue(&self.out_queue_tx, ctx, message);
    }
}
