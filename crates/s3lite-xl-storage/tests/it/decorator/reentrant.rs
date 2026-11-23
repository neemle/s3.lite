use crate::common::*;
use s3lite_types::cmd::StorageError as SE;
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::{DeleteVersionOpts, NSScannerOpts, RenameMove, StoragePath};
use s3lite_types::cmd::{DeleteOptions, DiskInfoOptions, FileInfoVersions};
use s3lite_types::reloc::erasure::WalkDirOptions;
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_xl_storage::cmd::{OsMetrics, XlStorageDiskIDCheck, new_xl_storage, new_xl_storage_disk_id_check};
use s3lite_xl_storage::host::{DefaultXlStorageHost, TraceBus, WalkDirWriter, XlStorageHost};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// Calls the drive from inside its walk hook, with the context of the tracked walk.
pub(super) struct Reentrant {
    pub(super) disk: OnceLock<Arc<XlStorageDiskIDCheck>>,
    pub(super) bus: TraceBus,
    pub(super) os: OsMetrics,
    pub(super) seen: Mutex<Vec<(bool, u32)>>,
    pub(super) scanner_sleeps: Mutex<Option<bool>>,
}

#[async_trait]
impl XlStorageHost for Reentrant {
    fn is_cicd(&self) -> bool {
        true
    }
    fn trace(&self) -> TraceBus {
        self.bus.clone()
    }
    fn os_metrics(&self) -> &OsMetrics {
        &self.os
    }
    async fn ns_scanner(&self, _disk: &Arc<s3lite_xl_storage::cmd::XlStorage>, _ctx: &Ctx, request: s3lite_xl_storage::host::NsScanRequest) -> anyhow::Result<DataUsageCache> {
        *self.scanner_sleeps.lock().unwrap() = Some((request.we_sleep)());
        Ok(request.cache)
    }
    async fn walk_dir(&self, _disk: &s3lite_xl_storage::cmd::XlStorage, ctx: &Ctx, _opts: WalkDirOptions, _wr: WalkDirWriter) -> anyhow::Result<()> {
        let disk = self.disk.get().unwrap();
        let nested = disk.stat_vol(ctx, ".minio.sys/tmp".to_string()).await.is_ok();
        let info = disk.disk_info(ctx, DiskInfoOptions { no_op: true, ..Default::default() }).await.unwrap();
        self.seen.lock().unwrap().push((nested, info.metrics.total_waiting));
        Ok(())
    }
}
