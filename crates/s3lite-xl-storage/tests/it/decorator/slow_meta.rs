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

// ---- a host with a deadline of nothing, and a host whose hook calls the drive back ----

/// A host with a short drive deadline whose `xl.meta` settings (read inside the deadline of a metadata write) are slow.
pub(super) struct SlowMeta(pub(super) DefaultXlStorageHost);

#[async_trait]
impl XlStorageHost for SlowMeta {
    fn is_cicd(&self) -> bool {
        true
    }
    fn drive_max_timeout(&self) -> Duration {
        Duration::from_millis(50)
    }
    fn xl_meta_settings(&self) -> s3lite_types::cmd::XlMetaSettings {
        std::thread::sleep(Duration::from_millis(500));
        Default::default()
    }
    fn trace(&self) -> TraceBus {
        self.0.trace()
    }
    fn os_metrics(&self) -> &OsMetrics {
        self.0.os_metrics()
    }
}
