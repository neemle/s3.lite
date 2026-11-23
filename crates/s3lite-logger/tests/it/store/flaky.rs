use anyhow::Result;
use s3lite_logger::internal::store::{Key, StoreTarget};
use std::sync::atomic::{AtomicUsize, Ordering};

pub(super) struct Flaky {
    pub(super) fail_first: usize,
    pub(super) calls: AtomicUsize,
    pub(super) sent: parking_lot::Mutex<Vec<String>>,
}

impl StoreTarget for Flaky {
    fn name(&self) -> String {
        "flaky".into()
    }
    fn send_from_store(&self, key: Key) -> Result<()> {
        if self.calls.fetch_add(1, Ordering::SeqCst) < self.fail_first {
            anyhow::bail!("target offline");
        }
        self.sent.lock().push(key.string());
        Ok(())
    }
}
