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
use crate::common::test_env::TestEnv;

pub static TEST_ENV: LazyLock<Arc<TestEnv>> = LazyLock::new(TestEnv::new);

// ---- objects: versions and staged data on a drive with one volume ----

pub const BUCKET: &str = "bucket-a";
