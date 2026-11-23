use crate::cmd::xl_storage::XlStorage;
use s3lite_types::cmd::DiskMetrics;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use arc_swap::ArcSwap;
use s3lite_ctx::Ctx;
use crate::internal::cachevalue;
use crate::cmd::xl_storage_disk_id_check::STORAGE_METRIC_COUNT;
use crate::cmd::xl_storage_disk_id_check::LockedLastMinuteLatency;
use crate::cmd::xl_storage_disk_id_check::DiskHealthTracker;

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
