use s3lite_ctx::Ctx;

// Helper standing in for context.WithTimeout: returns child ctx and a cancel guard (cancels on drop).
pub(crate) struct CancelFunc(pub Ctx);

impl Drop for CancelFunc {
    fn drop(&mut self) {
        (self.0).cancel();
    }
}
