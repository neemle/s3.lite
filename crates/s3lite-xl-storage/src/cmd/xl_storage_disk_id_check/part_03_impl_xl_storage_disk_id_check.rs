use anyhow::anyhow;
use crate::cmd::xl_storage_disk_id_check::part_01_storage_metric::{XlStorageDiskIDCheck, now_nano};
use crate::cmd::xl_storage_disk_id_check::part_02_impl_xl_storage_disk_id_check::HealthDiskCtxValue;
use crate::host::XlStorageHost;
use crate::support::{context_canceled, storage_log_always_if};
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_sysio::disk;
use s3lite_types::cmd::{DeleteOptions, HTTPRangeSpecMethods};
use s3lite_types::cmd::storage_errors::{StorageError, os_err_to_file_err};
use s3lite_types::prelude::Error;
use s3lite_types::reloc::misc::must_get_uuid;
use std::sync::Arc;
use std::time::Duration;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use std::sync::atomic::Ordering;
use rand::RngExt;
use s3lite_ctx::Ctx;
use crate::internal::logger;

/// The content of the file the health checks of a drive write, read back and delete (the last byte tells a short
/// read from a complete one).
const TO_WRITE: [u8; 2049] = {
    let mut content = [0u8; 2049];
    content[2048] = 42;
    content
};

// clampToTimeout reduces a check window by a second when the drive max timeout is not larger than the window.
pub(super) fn clamp_to_timeout(window: Duration, max_timeout: Duration) -> Duration {
    if max_timeout > window {
        return window;
    }
    let reduced = max_timeout.saturating_sub(Duration::from_secs(1));
    if reduced.is_zero() { max_timeout } else { reduced }
}

impl XlStorageDiskIDCheck {
    /// monitorDiskStatus should be called once when a drive has been marked offline.
    /// Once the disk has been deemed ok, it will return to online status.
    pub(crate) async fn monitor_disk_status(self: Arc<Self>, probe_name: String) {
        let mut ticker = tokio::time::interval_at(tokio::time::Instant::now() + Duration::from_secs(5), Duration::from_secs(5));

        loop {
            ticker.tick().await;
            if context_canceled(&self.disk_ctx) {
                return;
            }

            if !self.probe_write_read_delete(&probe_name).await {
                continue;
            }

            logger::event(&Ctx::background(), "healthcheck",
                &format!("node({}): Read/Write/Delete successful, bringing drive {} online", self.storage.host.local_node_name(), self.storage.string()), &[]);
            self.health.faulty.store(false, Ordering::SeqCst);
            self.health.waiting.fetch_sub(1, Ordering::SeqCst);
            return;
        }
    }

    /// probeWriteReadDelete writes, reads back and deletes the health check file; true when all of it succeeded.
    pub(crate) async fn probe_write_read_delete(&self, probe_name: &str) -> bool {
        let background = Ctx::background();
        if self.storage.write_all(&background, self.storage.sys.tmp(), probe_name, TO_WRITE.to_vec()).await.is_err() {
            return false;
        }

        match self.storage.read_all(&background, self.storage.sys.tmp(), probe_name).await {
            Ok(data) if data.len() == TO_WRITE.len() => {}
            _ => return false,
        }

        let options = DeleteOptions { recursive: false, immediate: false, ..Default::default() };
        self.storage.delete(&background, self.storage.sys.tmp(), probe_name, options).await.is_ok()
    }

    /// Checks every few seconds that the drive is writable and can be read back, unless it has answered a call
    /// recently. A drive that does not answer within the drive max timeout is taken offline.
    pub async fn monitor_disk_writable(self: Arc<Self>) {
        // We check every 15 seconds if the disk is writable and we can read back.
        // If the disk has completed an operation successfully within last 5 seconds, don't check it.
        // If disk max timeout is smaller than these windows reduce them by a second.
        let max_timeout = self.storage.host.drive_max_timeout();
        let check_every = clamp_to_timeout(Duration::from_secs(15), max_timeout);
        let skip_if_success_before = clamp_to_timeout(Duration::from_secs(5), max_timeout);

        let mut ticker = tokio::time::interval_at(tokio::time::Instant::now() + check_every, check_every);
        let probe_name = must_get_uuid();

        loop {
            tokio::select! {
                _ = self.disk_ctx.cancelled() => {
                    return;
                }
                _ = ticker.tick() => {
                    self.monitor_tick(&probe_name, skip_if_success_before).await;
                }
            }
        }
    }

    /// monitorTick runs one check of monitorDiskWritable.
    pub(crate) async fn monitor_tick(self: &Arc<Self>, probe_name: &str, skip_if_success_before: Duration) {
        if self.health.is_faulty() {
            return;
        }

        let since_success = Duration::from_nanos((now_nano() - self.health.last_success.last_success_nanos()).max(0) as u64);
        if since_success < skip_if_success_before {
            // We recently saw a success - no need to check.
            return;
        }

        // Offset checks a bit.
        let jitter: u64 = rand::rng().random_range(0..1_000_000_000u64);
        tokio::time::sleep(Duration::from_nanos(jitter)).await;

        let probe_ctx = self.disk_ctx.child();
        self.spawn_offline_watchdog(probe_ctx.clone(), probe_name);
        self.probe_write_read(probe_name).await;
        probe_ctx.cancel();
    }

    /// goOffline marks the drive faulty (once) and starts monitorDiskStatus for it.
    pub(crate) fn go_offline(self: &Arc<Self>, probe_name: &str, reason: Error) {
        if self.health.faulty.swap(true, Ordering::SeqCst) {
            return;
        }
        let error = anyhow!("node({}): taking drive {} offline: {}", self.storage.host.local_node_name(), self.storage.string(), reason);
        storage_log_always_if(&self.disk_ctx, Some(&error), &[]);
        self.health.waiting.fetch_add(1, Ordering::SeqCst);
        tokio::spawn(self.clone().monitor_disk_status(probe_name.to_string()));
    }

    /// spawnOfflineWatchdog takes the drive offline when the probe (which cancels `probe_ctx` when it is done) outlasts
    /// the drive max timeout.
    pub(crate) fn spawn_offline_watchdog(self: &Arc<Self>, probe_ctx: Ctx, probe_name: &str) {
        let started = std::time::Instant::now();
        let (disk, probe_name) = (self.clone(), probe_name.to_string());
        let timeout = self.storage.host.drive_max_timeout();
        tokio::spawn(async move {
            tokio::select! {
                _ = probe_ctx.cancelled() => {}
                _ = tokio::time::sleep(timeout) => {
                    let spent = Duration::from_millis(started.elapsed().as_millis() as u64);
                    disk.go_offline(&probe_name, anyhow!("unable to write+read for {spent:?}"));
                }
            }
        });
    }

    /// probeWriteRead writes the health check file and reads it back, going offline on faulty drive errors.
    pub(crate) async fn probe_write_read(self: &Arc<Self>, probe_name: &str) {
        let background = Ctx::background();
        if let Err(error) = self.storage.write_all(&background, self.storage.sys.tmp(), probe_name, TO_WRITE.to_vec()).await {
            self.offline_if_faulty(probe_name, "write", error);
            return;
        }
        // A short read has err == nil, and osErrToFileErr(nil) != StorageError::FaultyDisk: nothing to report.
        if let Err(error) = self.storage.read_all(&background, self.storage.sys.tmp(), probe_name).await {
            self.offline_if_faulty(probe_name, "read", error);
        }
    }

    /// offlineIfFaulty takes the drive offline when an error of a probe is a faulty drive error.
    pub(crate) fn offline_if_faulty(self: &Arc<Self>, probe_name: &str, what: &str, error: Error) {
        let error = s3lite_errkit::Shared::new(error);
        let mapped = os_err_to_file_err(Some(error.error()));
        if mapped.is_some_and(|mapped| s3lite_errkit::has(&mapped, &StorageError::FaultyDisk)) {
            self.go_offline(probe_name, anyhow!("unable to {what}: {error}"));
        }
    }
}

/// diskHealthCheckOK records a sign of life of the drive when the context carries a health tracker and `err` is
/// no error or the end of a stream.
pub fn disk_health_check_ok(ctx: &Ctx, err: Option<&Error>) {
    if let Some(tracker) = ctx.value::<Arc<HealthDiskCtxValue>>()
        && err.is_none_or(s3lite_errkit::is_stream_end)
    {
        tracker.log_success();
    }
}

/// A reader that records a sign of life of the drive on every successful read.
struct HealthReader<R> {
    tracker: Arc<HealthDiskCtxValue>,
    reader: R,
}

impl<R: std::io::Read> std::io::Read for HealthReader<R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let count = self.reader.read(buffer)?;
        if count > 0 {
            self.tracker.log_success();
        }
        Ok(count)
    }
}

/// A writer that records a sign of life of the drive on every complete write.
struct HealthWriter<W> {
    tracker: Arc<HealthDiskCtxValue>,
    writer: W,
}

impl<W: std::io::Write> std::io::Write for HealthWriter<W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let count = self.writer.write(bytes)?;
        if count == bytes.len() {
            self.tracker.log_success();
        }
        Ok(count)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.writer.flush()
    }
}

/// diskHealthReader wraps `reader` so that every successful read updates the health of the drive of the context (if
/// the context has one). To be used directly at the syscall level, otherwise buffered operations may report false
/// health.
pub(crate) fn disk_health_reader(ctx: &Ctx, reader: impl std::io::Read + Send + 'static) -> Box<dyn std::io::Read + Send> {
    match ctx.value::<Arc<HealthDiskCtxValue>>() {
        Some(tracker) => Box::new(HealthReader { tracker, reader }),
        None => Box::new(reader),
    }
}

/// diskHealthWriter wraps `writer` so that every successful write updates the health of the drive of the context (if
/// the context has one). To be used directly at the syscall level, otherwise buffered operations may report false
/// health.
pub(crate) fn disk_health_writer(ctx: &Ctx, writer: impl std::io::Write + Send + 'static) -> Box<dyn std::io::Write + Send> {
    match ctx.value::<Arc<HealthDiskCtxValue>>() {
        Some(tracker) => Box::new(HealthWriter { tracker, writer }),
        None => Box::new(writer),
    }
}
