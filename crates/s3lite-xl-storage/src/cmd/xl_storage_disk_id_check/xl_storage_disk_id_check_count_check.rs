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
use crate::cmd::xl_storage_disk_id_check::done_func::DoneFunc;
use crate::cmd::xl_storage_disk_id_check::disk_health::ctx_err;
use crate::cmd::xl_storage_disk_id_check::xl_storage_disk_id_check::XlStorageDiskIDCheck;
use crate::cmd::xl_storage_disk_id_check::health_disk_ctx_value::HealthDiskCtxValue;
use crate::cmd::xl_storage_disk_id_check::tracked_call::TrackedCall;
use crate::cmd::xl_storage_disk_id_check::finished_call::FinishedCall;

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

impl XlStorageDiskIDCheck {
/// Starts a tracked call: refused when the context is canceled, the drive is faulty or was replaced. A call that is
    /// made while a tracked call of the drive is on the way (by an engine hook, for example) is counted in the metrics
    /// but not tracked again, which avoids deadlocks.
    pub(crate) fn begin(&self, ctx: &Ctx, metric: StorageMetric, paths: &[&str]) -> Result<TrackedCall<'_>> {
        if context_canceled(ctx) {
            return Err(ctx_err(ctx));
        }
        self.health.faulty_check()?;
        // Verify if the disk is not stale
        // - missing format.json (unformatted drive)
        // - format.json is valid but invalid 'uuid'
        self.check_disk_stale()?;

        let timeout = self.storage.host.drive_max_timeout();
        let done = self.update_storage_metrics(metric, paths);
        if ctx.value::<Arc<HealthDiskCtxValue>>().is_some() {
            return Ok(TrackedCall { ctx: ctx.clone(), done, timeout });
        }
        self.health.waiting.fetch_add(1, Ordering::SeqCst);
        let ctx = ctx.with_value(self.health.last_success.clone());
        Ok(TrackedCall { ctx, done: self.tracked_done(done), timeout })
    }

/// The end of a tracked call: it ends the wait and records a success (or the end of a stream) as a sign of life.
    pub(super) fn tracked_done<'a>(&'a self, done: DoneFunc<'a>) -> DoneFunc<'a> {
        Box::new(move |size: i64, err: Option<&Error>| {
            self.health.waiting.fetch_sub(1, Ordering::SeqCst);
            if err.is_none_or(s3lite_errkit::is_stream_end) {
                self.health.last_success.log_success();
            }
            done(size, err);
        })
    }

/// Counts a call and its latency, and publishes it to the storage trace when somebody listens.
    pub(crate) fn update_storage_metrics(&self, metric: StorageMetric, paths: &[&str]) -> DoneFunc<'_> {
        let start_time = std::time::SystemTime::now();
        let start_instant = std::time::Instant::now();
        let trace = self.storage.host.trace().num_subscribers(admin_types::TRACE_STORAGE) > 0;
        let paths: Vec<String> = paths.iter().map(std::string::ToString::to_string).collect();
        Box::new(move |size: i64, err: Option<&Error>| {
            let duration = start_instant.elapsed();

            self.api_calls[metric as usize].fetch_add(1, Ordering::SeqCst);
            self.count_availability_err(err);
            self.api_latencies[metric as usize].add(duration);

            if trace {
                self.storage.host.trace().publish(self.storage_trace(&FinishedCall { metric, start_time, duration }, size, err, &paths));
            }
        })
    }

/// The trace event of one finished call: the drive and the paths of the call, the error counters of the drive.
    pub(super) fn storage_trace(&self, call: &FinishedCall, size: i64, err: Option<&Error>, paths: &[String]) -> admin_types::TraceInfo {
        let mut trace_path = vec![self.storage.string()];
        trace_path.extend(paths.iter().cloned());
        let custom = HashMap::from([
            ("total-errs-timeout".to_string(), self.total_errs_timeout.load(Ordering::SeqCst).to_string()),
            ("total-errs-availability".to_string(), self.total_errs_availability.load(Ordering::SeqCst).to_string()),
        ]);
        admin_types::TraceInfo {
            trace_type: admin_types::TRACE_STORAGE,
            time: call.start_time.into(),
            node_name: self.storage.host.local_node_name(),
            func_name: "storage.".to_string() + call.metric.name(),
            duration: call.duration,
            bytes: size,
            path: trace_path.join(" "),
            error: err.map(std::string::ToString::to_string).unwrap_or_default(),
            custom,
            ..Default::default()
        }
    }

// countAvailabilityErr counts a faulty-drive or deadline error in the availability (and timeout) error counters.
    pub(super) fn count_availability_err(&self, err: Option<&Error>) {
        let Some(error) = err else { return };
        if s3lite_ctx::is_deadline_exceeded(error) {
            self.total_errs_timeout.fetch_add(1, Ordering::SeqCst);
            self.total_errs_availability.fetch_add(1, Ordering::SeqCst);
        } else if s3lite_errkit::has(error, &StorageError::FaultyDisk) || s3lite_errkit::has(error, &StorageError::FaultyRemoteDisk) {
            self.total_errs_availability.fetch_add(1, Ordering::SeqCst);
        }
    }

/// checkID will check if the disk ID matches the provided ID.
    pub(crate) fn check_id(&self, want_id: &str) -> Result<()> {
        if want_id.is_empty() {
            return Ok(());
        }
        let id = self.storage.get_disk_id()?;
        if id != want_id {
            return Err(anyhow!("disk ID {want_id} does not match. disk reports {id}"));
        }
        Ok(())
    }

/// A drive that was replaced (the ID in its format.json is not the one remembered) is refused.
    pub(crate) fn check_disk_stale(&self) -> Result<()> {
        let remembered = self.disk_id.load();
        if remembered.as_str() == EMPTY_DISK_ID {
            // For empty disk-id we allow the call as the server might be
            // coming up and trying to read format.json or create format.json
            return Ok(());
        }
        // Any error of reading `format.json` is the error of the call.
        if **remembered == self.storage.get_disk_id()? {
            return Ok(());
        }
        // not the same disk we remember, take it offline.
        Err(StorageError::DiskNotFound.into())
    }

// fillMetrics sets the per-drive counters (and, when asked for, the API metrics) of a DiskInfo.
    pub(crate) fn fill_metrics(&self, info: &mut DiskInfo, with_metrics: bool) {
        if with_metrics {
            info.metrics = self.get_metrics();
        }
        info.metrics.total_writes = self.total_writes.load(Ordering::SeqCst);
        info.metrics.total_deletes = self.total_deletes.load(Ordering::SeqCst);
        info.metrics.total_waiting = self.health.waiting.load(Ordering::SeqCst) as u32;
        info.metrics.total_errors_timeout = self.total_errs_timeout.load(Ordering::SeqCst);
        info.metrics.total_errors_availability = self.total_errs_availability.load(Ordering::SeqCst);
    }

/// The outcome of `DiskInfo`: a faulty drive is reported as faulty (for the server info output and the alerts), and
    /// the DiskInfo of the backend must come from the drive whose ID is remembered, if one is.
    pub(crate) async fn disk_info_outcome(&self, ctx: &Ctx, options: DiskInfoOptions, info: &mut DiskInfo) -> Result<()> {
        self.health.faulty_check()?;
        if options.no_op {
            return Ok(());
        }
        *info = self.storage.disk_info(ctx, options).await?;

        // check cached diskID against backend
        // only if its non-empty.
        let cached_id = self.disk_id.load();
        if !cached_id.is_empty() && **cached_id != info.id {
            return Err(StorageError::DiskNotFound.into());
        }
        Ok(())
    }

/// The deletes of a successful DeleteVersions: the delete markers count as writes, the versions as deletes.
    pub(crate) fn count_deleted_versions(&self, errs: &[Option<Error>], versions: &[FileInfoVersions]) {
        let succeeded = errs.iter().zip(versions).filter(|(error, _)| error.is_none());
        let (markers, deleted): (Vec<&FileInfo>, Vec<&FileInfo>) =
            succeeded.flat_map(|(_, value)| value.versions.iter()).partition(|file_info| file_info.deleted);
        // Delete markers are a write operation not a permanent delete.
        self.add_writes(markers.len() as u64);
        self.add_deletes(deleted.len() as u64);
    }

/// Counts `count` more writes of the drive (the counter is kept in an attribute of its format file as well).
    pub(crate) fn add_writes(&self, count: u64) {
        if count > 0 {
            let _ = self.storage.set_write_attribute(self.total_writes.fetch_add(count, Ordering::SeqCst) + count); // Go ignores the returned error
        }
    }

/// Counts `count` more deletes of the drive.
    pub(crate) fn add_deletes(&self, count: u64) {
        if count > 0 {
            let _ = self.storage.set_delete_attribute(self.total_deletes.fetch_add(count, Ordering::SeqCst) + count); // Go ignores the returned error
        }
    }

/// Counts a successful DeleteVersion: an undone write takes one write back, a delete marker is a write.
    pub(crate) fn count_delete_version(&self, undo_write: bool, deleted_marker: bool) {
        if undo_write {
            let _ = self.storage.set_write_attribute(self.total_writes.fetch_sub(1, Ordering::SeqCst).wrapping_sub(1));
        } else if deleted_marker {
            self.add_writes(1);
        } else {
            self.add_deletes(1);
        }
    }
}
