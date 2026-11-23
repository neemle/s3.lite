use async_trait::async_trait;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use std::sync::{Arc, LazyLock, Mutex};
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::{Endpoint, new_endpoint};
use s3lite_types::reloc::erasure::WalkDirOptions;
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_xl_storage::cmd::{OsMetrics, XlStorage, XlStorageDiskIDCheck, new_xl_storage, new_xl_storage_disk_id_check};
use s3lite_xl_storage::host::{NsScanRequest, TraceBus, WalkDirWriter, XlStorageHost};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// Where a drive sits in the pool / set / drive layout of a deployment.
#[derive(Clone, Copy, Debug)]
pub struct DrivePosition {
    pub pool: i64,
    pub set: i64,
    pub disk: i64,
}
