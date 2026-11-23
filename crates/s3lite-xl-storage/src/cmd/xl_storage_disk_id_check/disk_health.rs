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
use crate::cmd::xl_storage_disk_id_check::xl_storage_disk_id_check::XlStorageDiskIDCheck;
use crate::cmd::xl_storage_disk_id_check::locked_last_minute_latency::LockedLastMinuteLatency;
use crate::cmd::xl_storage_disk_id_check::health_disk_ctx_value::HealthDiskCtxValue;
use crate::cmd::xl_storage_disk_id_check::disk_health_tracker::DiskHealthTracker;
use crate::cmd::xl_storage_disk_id_check::health_reader::HealthReader;
use crate::cmd::xl_storage_disk_id_check::health_writer::HealthWriter;

// ctx.Err() as an error value (never nil here since the ctx is known to be canceled).
pub(super) fn ctx_err(ctx: &Ctx) -> Error {
    anyhow::Error::from(ctx.err().unwrap_or(s3lite_ctx::CtxError::Canceled))
}

pub(super) fn now_nano() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|duration| duration.as_nanos() as i64).unwrap_or(0)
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

/// The size of a call that moves no data.
pub(crate) fn no_size<T>(_result: &Result<T>) -> i64 {
    0
}

// clampToTimeout reduces a check window by a second when the drive max timeout is not larger than the window.
pub(super) fn clamp_to_timeout(window: Duration, max_timeout: Duration) -> Duration {
    if max_timeout > window {
        return window;
    }
    let reduced = max_timeout.saturating_sub(Duration::from_secs(1));
    if reduced.is_zero() { max_timeout } else { reduced }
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
