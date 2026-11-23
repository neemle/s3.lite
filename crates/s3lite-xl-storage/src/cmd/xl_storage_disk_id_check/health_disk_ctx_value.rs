use std::sync::atomic::{AtomicI64, Ordering};
use crate::cmd::xl_storage_disk_id_check::disk_health::now_nano;

/// The last success of the calls of a drive, shared with the calls through their context.
pub(crate) struct HealthDiskCtxValue {
    pub(super) last_success: AtomicI64,
}

impl HealthDiskCtxValue {
pub(super) fn new() -> HealthDiskCtxValue {
        HealthDiskCtxValue { last_success: AtomicI64::new(now_nano()) }
    }

/// logSuccess will update the last successful operation time.
    pub(crate) fn log_success(&self) {
        self.last_success.store(now_nano(), Ordering::SeqCst);
    }

/// The time of the last success in nanoseconds since the epoch.
    pub(crate) fn last_success_nanos(&self) -> i64 {
        self.last_success.load(Ordering::SeqCst)
    }
}
