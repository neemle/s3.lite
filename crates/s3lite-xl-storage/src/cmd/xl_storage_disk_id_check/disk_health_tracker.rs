use crate::prelude::Result;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use s3lite_types::cmd::storage_errors::StorageError;
use crate::cmd::xl_storage_disk_id_check::HealthDiskCtxValue;

/// The health of a drive as the calls to it show it.
pub(crate) struct DiskHealthTracker {
    pub last_success: Arc<HealthDiskCtxValue>,
    /// Set when the drive is taken offline, until the monitor sees it answer again.
    pub faulty: AtomicBool,
    /// The calls in flight and the offline drive (which counts as waiting until it is back).
    pub waiting: AtomicI32,
}

impl Default for DiskHealthTracker {
    fn default() -> Self {
        DiskHealthTracker { last_success: Arc::new(HealthDiskCtxValue::new()), faulty: AtomicBool::new(false), waiting: AtomicI32::new(0) }
    }
}

impl DiskHealthTracker {
pub(crate) fn is_faulty(&self) -> bool {
        self.faulty.load(Ordering::SeqCst)
    }

pub(super) fn faulty_check(&self) -> Result<()> {
        if self.is_faulty() {
            return Err(StorageError::FaultyDisk.into());
        }
        Ok(())
    }
}
