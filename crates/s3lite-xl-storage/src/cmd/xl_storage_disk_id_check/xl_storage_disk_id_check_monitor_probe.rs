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
use crate::cmd::xl_storage_disk_id_check::disk_health::{clamp_to_timeout, now_nano};
use crate::cmd::xl_storage_disk_id_check::xl_storage_disk_id_check::XlStorageDiskIDCheck;
use crate::cmd::xl_storage_disk_id_check::constants::TO_WRITE;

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
