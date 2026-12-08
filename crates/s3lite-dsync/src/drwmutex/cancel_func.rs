use tokio_util::sync::CancellationToken;

// ---- context helpers ----

/// Dropping a CancelFunc cancels its context; CancelFunc::call() cancels explicitly.
pub struct CancelFunc(pub CancellationToken);

impl CancelFunc {
pub fn call(&self) {
        self.0.cancel();
    }
}

impl Drop for CancelFunc {
    fn drop(&mut self) {
        self.0.cancel();
    }
}
