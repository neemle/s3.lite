use s3lite_logger::internal::store as store;
use crate::common::ctx;
use anyhow::Result;
use s3lite_logger::internal::store::{BatchConfig, Key, Store, StoreTarget, new_batch, new_queue_store};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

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
