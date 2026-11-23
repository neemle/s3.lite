use crate::internal::ioutil as xioutil;
use crate::cmd::xl_storage::{ByteRange, DeleteVersionReq, MetaTarget, SyncFileSource, VolumePath, XlStorage};
use s3lite_types::cmd::{
    CheckPartsResp, DeleteOptions, DiskInfo, DiskInfoOptions, DiskMetrics, FileInfo,
    FileInfoVersions, ObjectPartInfo, RawFileInfo, RenameDataResp, RenameOptions, StatInfo,
    UpdateMetadataOpts, VolInfo,
};
use s3lite_types::domain::types::last_minute::{AccElem, LastMinuteLatency};
use s3lite_types::reloc::misc::{EMPTY_DISK_ID, must_get_uuid};
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::time::Duration;
use s3lite_rt::supervisor::spawn_supervised;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicU64, Ordering};
use arc_swap::ArcSwap;
use s3lite_ctx::Ctx;
use crate::internal::{cachevalue, logger};
use crate::cmd::StorageMetric;
use crate::support::{context_canceled, erase_writer_lifetime, storage_log_always_if};
use s3lite_ports::ports::storage::{
    DeleteVersionOpts, FileSlice, FileSource, NSScannerOpts, RenameMove, StoragePath, VersionLoc,
};
use s3lite_types::cmd::storage_errors::{StorageError, os_err_to_file_err};
use anyhow::anyhow;
use std::collections::HashMap;
use std::future::Future;
use crate::admin_types;
use rand::RngExt;
use s3lite_time::Timestamp;
use crate::host::NsScanRequest;
use s3lite_ports::cmd::healing_tracker::HealingTracker;
use s3lite_types::cmd::endpoint::Endpoint;
use s3lite_types::reloc::erasure::{BitrotVerifier, WalkDirOptions};
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_types::reloc::xl_consts::ReadOptions;
use crate::domain::kernel::pathx;
use crate::cmd::xl_storage_disk_id_check::health_disk_ctx_value::HealthDiskCtxValue;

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
