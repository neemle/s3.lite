use tokio_util::sync::CancellationToken;

// ---- context helpers (Go: context.WithTimeout / context.CancelFunc) ----

/// Dropping a CancelFunc cancels its context (Go: `defer cancel()`); CancelFunc::call() cancels explicitly.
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
