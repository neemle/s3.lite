use std::collections::HashMap;
use std::io::Cursor;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::HealingTracker;
use s3lite_ports::ports::storage::{
    DeleteVersionOpts, FileSlice, FileSource, NSScannerOpts, RenameMove, StorageAPI, StoragePath, VersionLoc,
};
use s3lite_time::Timestamp;
use s3lite_types::cmd::{
    CheckPartsResp, DeleteOptions, DiskInfo, DiskInfoOptions, Endpoint, FileInfo, FileInfoVersions, ObjectPartInfo,
    RawFileInfo, RenameDataResp, RenameOptions, StatInfo, StorageError, UpdateMetadataOpts, VolInfo,
};
use s3lite_types::reloc::erasure::{BitrotVerifier, WalkDirOptions};
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_types::reloc::xl_consts::ReadOptions;
use s3lite_types::reloc::xl_consts::XL_STORAGE_FORMAT_FILE;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite};
use tokio::sync::Notify;

use crate::prelude::Result;

type PathKey = (String, String);

#[derive(Default)]
pub(crate) struct Drive {
    pub endpoint: Endpoint,
    pub info: DiskInfo,
    pub read_error: Option<StorageError>,
    pub write_error: Option<StorageError>,
    pub rename_error: Option<StorageError>,
    pub files: Mutex<HashMap<PathKey, Vec<u8>>>,
    pub versions: Mutex<HashMap<PathKey, FileInfo>>,
    pub id: Mutex<String>,
    pub closed: AtomicUsize,
    pub checks: Mutex<Vec<FileInfo>>,
    pub verifications: Mutex<Vec<FileInfo>>,
    pub check_error: Option<StorageError>,
    pub part_status: Vec<i32>,
    pub aborted: Notify,
}

fn path_key(path: StoragePath) -> PathKey {
    (path.volume, path.path)
}

pub(crate) fn numbered_drives(count: usize) -> Vec<Arc<Drive>> {
    (0..count).map(|_| Arc::new(Drive::default())).collect()
}

pub(crate) fn drive_slots(drives: &[Arc<Drive>]) -> Vec<Option<Arc<dyn StorageAPI>>> {
    drives
        .iter()
        .map(|drive| Some(drive.clone() as Arc<dyn StorageAPI>))
        .collect()
}

mod storage_api;
