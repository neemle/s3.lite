use anyhow::anyhow;
use crate::cmd::xl_storage::XlStorage;
use crate::cmd::xl_storage_disk_id_check::part_02_impl_xl_storage_disk_id_check::DiskHealthTracker;
use crate::host::XlStorageHost;
use s3lite_sysio::disk;
use s3lite_types::cmd::{DiskInfo, DiskMetrics};
use s3lite_types::domain::types::last_minute::{AccElem, LastMinuteLatency};
use s3lite_types::prelude::{Error, Result};
use s3lite_types::reloc::misc::EMPTY_DISK_ID;
use std::sync::Arc;
use std::time::Duration;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_rt::supervisor::spawn_supervised;
use std::sync::atomic::{AtomicU64, Ordering};
use arc_swap::ArcSwap;
use s3lite_ctx::Ctx;
use crate::internal::cachevalue;

/// Declares the calls of the drive that are counted and timed: the enum and the table of their names (the variant name
/// is the name shown in the metrics and the traces), so that a metric and its name cannot drift apart.
macro_rules! storage_metrics {
    ($($variant:ident),+ $(,)?) => {
        #[derive(Clone, Copy, Debug)]
        pub(crate) enum StorageMetric { $($variant),+ }

        /// The names of the metrics, in the order of [`StorageMetric`].
        pub(crate) const STORAGE_METRIC_NAMES: &[&str] = &[$(stringify!($variant)),+];
    };
}

storage_metrics!(
    MakeVolBulk, MakeVol, ListVols, StatVol, DeleteVol, WalkDir, ListDir, ReadFile, AppendFile, CreateFile,
    ReadFileStream, RenameFile, RenameData, CheckParts, Delete, DeleteVersions, VerifyFile, WriteAll, DeleteVersion,
    WriteMetadata, UpdateMetadata, ReadVersion, ReadXL, ReadAll, StatInfoFile, DeleteAbandonedParts, DiskInfo,
    DeleteBulk, RenamePart, ReadParts,
);

impl StorageMetric {
    pub(crate) fn name(self) -> &'static str {
        STORAGE_METRIC_NAMES[self as usize]
    }
}

/// The metric of a call reports its size and its error when the call ends.
pub(crate) type DoneFunc<'a> = Box<dyn FnOnce(i64, Option<&Error>) + Send + Sync + 'a>;

// ctx.Err() as an error value (never nil here since the ctx is known to be canceled).
pub(super) fn ctx_err(ctx: &Ctx) -> Error {
    anyhow::Error::from(ctx.err().unwrap_or(s3lite_ctx::CtxError::Canceled))
}

pub(super) fn now_nano() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|duration| duration.as_nanos() as i64).unwrap_or(0)
}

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

pub(crate) const STORAGE_METRIC_COUNT: usize = STORAGE_METRIC_NAMES.len();

impl XlStorageDiskIDCheck {
    /// The per-call counters and latencies, refreshed at most every five seconds.
    pub(crate) fn get_metrics(&self) -> DiskMetrics {
        let api_latencies = self.api_latencies.clone();
        let api_calls = self.api_calls.clone();
        self.metrics_cache.init_once(Duration::from_secs(5),
            cachevalue::Opts::default(),
            Arc::new(move || -> Result<DiskMetrics> {
                let mut disk_metric = DiskMetrics::default();
                for (name, (latency, calls)) in STORAGE_METRIC_NAMES.iter().zip(api_latencies.iter().zip(api_calls.iter())) {
                    disk_metric.last_minute.insert(name.to_string(), latency.total());
                    disk_metric.api_calls.insert(name.to_string(), calls.load(Ordering::SeqCst));
                }
                Ok(disk_metric)
            }),
        );

        let mut disk_metric = self.metrics_cache.get_with_ctx().unwrap_or_default();
        // Do not need this value to be cached.
        disk_metric.total_errors_timeout = self.total_errs_timeout.load(Ordering::SeqCst);
        disk_metric.total_errors_availability = self.total_errs_availability.load(Ordering::SeqCst);

        disk_metric
    }
}

/// The latencies of one kind of call over the last minute.
#[derive(Default)]
pub struct LockedLastMinuteLatency(parking_lot::Mutex<LastMinuteLatency>);

impl LockedLastMinuteLatency {
    pub fn add(&self, value: Duration) {
        self.add_size(value, 0);
    }

    /// Adds a call that took `value` and moved `size` bytes.
    pub fn add_size(&self, value: Duration, size: i64) {
        let seconds = now_nano() / 1_000_000_000;
        self.0.lock().add_all(seconds, AccElem { total: value.as_nanos() as i64, size, n: 1 });
    }

    /// The total call count and latency of the last minute.
    pub fn total(&self) -> AccElem {
        self.0.lock().get_total()
    }
}

pub fn new_xl_storage_disk_id_check(storage: Arc<XlStorage>, health_check: bool) -> Arc<XlStorageDiskIDCheck> {
    let monitored = health_check && storage.host.drive_active_monitoring();
    let disk = Arc::new(XlStorageDiskIDCheck {
        total_writes: AtomicU64::new(storage.get_write_attribute()),
        total_deletes: AtomicU64::new(storage.get_delete_attribute()),
        total_errs_availability: AtomicU64::new(0),
        total_errs_timeout: AtomicU64::new(0),
        api_calls: Arc::new(std::array::from_fn(|_| AtomicU64::new(0))),
        api_latencies: Arc::new(std::array::from_fn(|_| LockedLastMinuteLatency::default())),
        disk_id: ArcSwap::from_pointee(EMPTY_DISK_ID.to_string()),
        storage,
        health: DiskHealthTracker::default(),
        metrics_cache: cachevalue::new::<DiskMetrics>(),
        disk_ctx: Ctx::background().child(),
    });
    if monitored {
        let monitor = disk.clone();
        spawn_supervised("monitor disk writable", disk.disk_ctx.to_token(), move || monitor.clone().monitor_disk_writable());
    }
    disk
}
