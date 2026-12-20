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
    RawFileInfo, RenameDataResp, RenameOptions, StatInfo, StorageError, UpdateMetadataOpts, VolInfo, new_file_info,
};
use s3lite_types::reloc::erasure::{BitrotAlgorithm, BitrotVerifier, WalkDirOptions};
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_types::reloc::xl_consts::ReadOptions;
use s3lite_types::reloc::xl_consts::XL_STORAGE_FORMAT_FILE;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite};
use tokio::sync::Notify;

use crate::prelude::Result;

/// The sum of `data` under `algorithm`, which names a whole-file digest.
pub(crate) fn sum_of(algorithm: BitrotAlgorithm, data: &[u8]) -> Vec<u8> {
    s3lite_v1_shards::whole_file_sum(algorithm.whole_file_digest().unwrap(), data)
}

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

mod memory_drive_tests;
pub(crate) use memory_drive_tests::MemoryDrive;

/// A valid version of `object` in a 4+2 set (the identity distribution, so drive `i` holds shard `i + 1`) with one part
/// of `size` bytes, written at `secs` seconds after the epoch.
pub(crate) fn version_of(object: &str, size: i64, secs: i64) -> FileInfo {
    let mut file_info = new_file_info(object, 4, 2);
    file_info.volume = "bucket".to_string();
    file_info.name = object.to_string();
    file_info.size = size;
    file_info.mod_time = Timestamp::from_unix(secs, 0).unwrap();
    file_info.data_dir = "00000000-0000-0000-0000-000000000001".to_string();
    file_info.erasure.distribution = (1..=6).collect();
    file_info.erasure.index = 1;
    file_info.parts = vec![ObjectPartInfo { number: 1, size, actual_size: size, ..Default::default() }];
    file_info.metadata.insert("etag".to_string(), "etag-1".to_string());
    file_info
}
