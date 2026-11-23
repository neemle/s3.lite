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
use crate::cmd::xl_storage_disk_id_check::constants::STORAGE_METRIC_COUNT;
use crate::cmd::xl_storage_disk_id_check::locked_last_minute_latency::LockedLastMinuteLatency;
use crate::cmd::xl_storage_disk_id_check::disk_health_tracker::DiskHealthTracker;

// Detects change in underlying disk.
pub struct XlStorageDiskIDCheck {
    pub total_writes: AtomicU64,
    pub total_deletes: AtomicU64,
    pub(crate) total_errs_availability: AtomicU64, // Captures all data availability errors such as faulty disk, timeout errors.
    pub(crate) total_errs_timeout: AtomicU64, // Captures all timeout only errors

    pub(crate) api_calls: Arc<[AtomicU64; STORAGE_METRIC_COUNT]>,
    pub(crate) api_latencies: Arc<[LockedLastMinuteLatency; STORAGE_METRIC_COUNT]>,
    pub(crate) disk_id: ArcSwap<String>,
    pub storage: Arc<XlStorage>,
    pub(crate) health: DiskHealthTracker,

    pub(crate) metrics_cache: Arc<cachevalue::Cache<DiskMetrics>>,
    /// Cancelled when the drive is closed; ends the monitors of the drive.
    pub disk_ctx: Ctx,
}
