use anyhow::anyhow;
use crate::cmd::xl_storage_disk_id_check::part_01_storage_metric::{DoneFunc, XlStorageDiskIDCheck, ctx_err, now_nano};
use crate::host::XlStorageHost;
use crate::support::context_canceled;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::{RenameMove, StorageAPI};
use s3lite_types::cmd::{DiskInfo, DiskInfoOptions, EndpointsListExt, FileInfo, FileInfoVersions, HTTPRangeSpecMethods};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::prelude::{Error, Result};
use s3lite_types::reloc::misc::EMPTY_DISK_ID;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, Ordering};
use s3lite_ctx::Ctx;
use crate::admin_types;
use crate::internal::ioutil as xioutil;

/// The last success of the calls of a drive, shared with the calls through their context.
pub(crate) struct HealthDiskCtxValue {
    last_success: AtomicI64,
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

    fn faulty_check(&self) -> Result<()> {
        if self.is_faulty() {
            return Err(StorageError::FaultyDisk.into());
        }
        Ok(())
    }
}

/// One call of the drive that is tracked for its health and its metrics: the context to call with and the end of the
/// call, which reports the outcome.
pub(crate) struct TrackedCall<'a> {
    pub ctx: Ctx,
    done: DoneFunc<'a>,
    timeout: Duration,
}

/// The size of a call that moves no data.
pub(crate) fn no_size<T>(_result: &Result<T>) -> i64 {
    0
}

impl TrackedCall<'_> {
    /// Ends the call: the outcome of `result`, with the number of bytes it moved, goes to the health and the metrics.
    pub(crate) fn finish<T>(self, size: i64, result: Result<T>) -> Result<T> {
        self.end(size, result.as_ref().err());
        result
    }

    /// Ends the call with the outcome `err` (none for a success).
    pub(crate) fn end(self, size: i64, err: Option<&Error>) {
        (self.done)(size, err);
    }

    /// Runs `work` on a task of its own that is abandoned when the drive does not answer within its deadline, and ends
    /// the call with the size `size_of` finds in the outcome.
    pub(crate) async fn deadline<T, Fut>(
        self, size_of: impl FnOnce(&Result<T>) -> i64, work: impl FnOnce(Ctx) -> Fut + Send + 'static,
    ) -> Result<T>
    where
        T: Send + 'static,
        Fut: Future<Output = Result<T>> + Send + 'static,
    {
        let work_ctx = self.ctx.clone();
        let result = xioutil::with_deadline::<T, _, _>(self.ctx.to_token().clone(), self.timeout, move |_| work(work_ctx)).await;
        let size = size_of(&result);
        self.finish(size, result)
    }
}

/// When a storage call started, how long it took and which call it was.
struct FinishedCall {
    metric: StorageMetric,
    start_time: std::time::SystemTime,
    duration: Duration,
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
    fn tracked_done<'a>(&'a self, done: DoneFunc<'a>) -> DoneFunc<'a> {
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
    fn storage_trace(&self, call: &FinishedCall, size: i64, err: Option<&Error>, paths: &[String]) -> admin_types::TraceInfo {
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
    fn count_availability_err(&self, err: Option<&Error>) {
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

// RenameMovePaths lists the four path components of a RenameMove for the health tracker.
pub(crate) trait RenameMovePaths {
    fn paths(&self) -> [&str; 4];
}

impl RenameMovePaths for RenameMove {
    fn paths(&self) -> [&str; 4] {
        [&self.src.volume, &self.src.path, &self.dst.volume, &self.dst.path]
    }
}

// AsyncReadToRead adapts a borrowed async reader to a blocking std::io::Read (xlStorage's sync CreateFile).
pub(crate) struct AsyncReadToRead<'a>(pub &'a mut (dyn tokio::io::AsyncRead + Unpin + Send));

impl std::io::Read for AsyncReadToRead<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        s3lite_rt::block_on(tokio::io::AsyncReadExt::read(&mut *self.0, buffer))
    }
}

// ReadToAsyncRead adapts a std::io::Read (xlStorage's ReadFileStream) to tokio's AsyncRead; reads block inline.
pub(crate) struct ReadToAsyncRead(pub Box<dyn std::io::Read + Send>);

impl tokio::io::AsyncRead for ReadToAsyncRead {
    fn poll_read(mut self: std::pin::Pin<&mut Self>, _cx: &mut std::task::Context<'_>, buffer: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        let result = std::io::Read::read(&mut *self.0, buffer.initialize_unfilled()).map(|count| buffer.advance(count));
        std::task::Poll::Ready(result)
    }
}
