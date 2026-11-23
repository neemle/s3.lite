use crate::common::*;
use s3lite_types::cmd::StorageError as SE;
use async_trait::async_trait;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::cmd::healing_tracker::{HEALING_TRACKER_FILENAME, new_healing_tracker};
use s3lite_ports::ports::storage::{FileSource, StoragePath};
use s3lite_types::cmd::{DeleteOptions, DiskInfoOptions};
use s3lite_xl_storage::cmd::{OsMetrics, new_xl_storage, new_xl_storage_disk_id_check};
use s3lite_xl_storage::host::{TraceBus, XlStorageHost};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// A host whose modes can be set: what the server reads from its configuration.
pub(super) struct Knobs {
    pub(super) ci: bool,
    pub(super) single_drive: bool,
    pub(super) direct: bool,
    pub(super) sync: bool,
    pub(super) testing: bool,
    pub(super) inline_block: i64,
    pub(super) max_versions: i64,
    pub(super) root_threshold: AtomicU64,
    pub(super) migrate_errno: AtomicI32,
    pub(super) bus: TraceBus,
    pub(super) os: OsMetrics,
}

impl Knobs {
pub(super) fn new() -> Knobs {
        Knobs {
            ci: true,
            single_drive: false,
            direct: false,
            sync: false,
            testing: false,
            inline_block: 128 * 1024,
            max_versions: i64::MAX,
            root_threshold: AtomicU64::new(0),
            migrate_errno: AtomicI32::new(0),
            bus: s3lite_kernel::domain::kernel::pubsub::new(8),
            os: OsMetrics::default(),
        }
    }
}

#[async_trait]
impl XlStorageHost for Knobs {
    fn is_cicd(&self) -> bool {
        self.ci
    }
    fn is_erasure_sd(&self) -> bool {
        self.single_drive
    }
    fn odirect_enabled(&self) -> bool {
        self.direct
    }
    fn fs_osync(&self) -> bool {
        self.sync
    }
    fn is_testing(&self) -> bool {
        self.testing
    }
    fn inline_block(&self) -> i64 {
        self.inline_block
    }
    fn xl_meta_settings(&self) -> s3lite_types::cmd::XlMetaSettings {
        s3lite_types::cmd::XlMetaSettings { max_versions: self.max_versions, ..Default::default() }
    }
    fn root_disk_threshold(&self) -> u64 {
        self.root_threshold.load(Ordering::SeqCst)
    }
    fn trace(&self) -> TraceBus {
        self.bus.clone()
    }
    fn os_metrics(&self) -> &OsMetrics {
        &self.os
    }
    fn format_migrate(&self, export: &str, sys_dirs: &SysDirs) -> anyhow::Result<(Vec<u8>, std::fs::Metadata)> {
        let errno = self.migrate_errno.load(Ordering::SeqCst);
        if errno != 0 {
            return Err(std::io::Error::from_raw_os_error(errno).into());
        }
        let path = Path::new(export).join(sys_dirs.meta()).join("format.json");
        Ok((std::fs::read(&path)?, std::fs::metadata(&path)?))
    }
}
