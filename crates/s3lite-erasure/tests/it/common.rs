//! Fixtures: the drive host and drives on unique temporary directories.
#![allow(dead_code, unused_imports)]
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{Endpoint, FileInfo, ObjectPartInfo, new_endpoint, new_file_info};
use s3lite_xl_storage::cmd::{new_xl_storage, new_xl_storage_disk_id_check, XlStorage, XlStorageDiskIDCheck};
use s3lite_xl_storage::cmd::OsMetrics;
use s3lite_xl_storage::host::{DefaultXlStorageHost, TraceBus, XlStorageHost};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// The drive host: CI mode, so the temporary directory may sit on the root disk.
struct DriveHost(DefaultXlStorageHost);
impl XlStorageHost for DriveHost {
    fn is_cicd(&self) -> bool {
        true
    }
    fn trace(&self) -> TraceBus {
        self.0.trace()
    }
    fn os_metrics(&self) -> &OsMetrics {
        self.0.os_metrics()
    }
}

/// The system directory the fixtures pin: the upstream name of the volumes they build and compare with.
pub fn sys() -> SysDirs {
    SysDirs::new(".s3lite.sys").unwrap()
}

/// The engine host of the tests: the defaults, with the system directory of the fixtures.
pub struct LegacyHost;
impl s3lite_erasure::env::EngineHost for LegacyHost {
    fn sys_dirs(&self) -> SysDirs {
        sys()
    }
}

/// The host every drive of the tests is opened with.
pub fn drive_host() -> Arc<dyn XlStorageHost> {
    Arc::new(DriveHost(DefaultXlStorageHost::new()))
}

/// What the tests give the streaming bitrot writers: the drive operation timeout (the config default is 30 s) and a
/// default shard pool.
pub fn shard_io() -> s3lite_erasure::cmd::ShardIo {
    s3lite_erasure::cmd::ShardIo::standalone(std::time::Duration::from_secs(30))
}

pub fn ctx() -> Ctx {
    Ctx::background()
}

/// A drive on a unique temporary directory, removed on drop.
pub struct Drive {
    pub dir: PathBuf,
    pub disk: Arc<XlStorageDiskIDCheck>,
}

impl Drop for Drive {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Drive {
    pub fn api(&self) -> Arc<dyn StorageAPI> {
        self.disk.clone()
    }
    pub fn path(&self, rel: &str) -> PathBuf {
        self.dir.join(rel)
    }
}

fn unique_dir(tag: &str) -> PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .subsec_nanos();
    std::env::temp_dir().join(format!("s3lite-er-it-{}-{}-{}-{}", tag, std::process::id(), n, nanos))
}

/// The endpoint of a local directory at the given position of the pool / set / drive layout.
pub fn endpoint(directory: &Path, pool: i64, set: i64, disk: i64) -> Endpoint {
    let mut ep = new_endpoint(directory.to_str().unwrap()).expect("local endpoint");
    ep.pool_idx = pool;
    ep.set_idx = set;
    ep.disk_idx = disk;
    ep
}

/// Opens an unformatted drive at position `disk` of set 0.
pub fn open_drive(tag: &str, disk: i64) -> Drive {
    open_drive_at(tag, 0, disk)
}

/// Opens an unformatted drive at position `disk` of set `set`.
pub fn open_drive_at(tag: &str, set: i64, disk: i64) -> Drive {
    let directory = unique_dir(tag);
    let xl = new_xl_storage(endpoint(&directory, 0, set, disk), false, drive_host(), sys()).expect("newXLStorage");
    Drive {
        dir: directory,
        disk: new_xl_storage_disk_id_check(xl, false),
    }
}

/// `n` unformatted drives of one set.
pub fn open_drives(tag: &str, n: usize) -> Vec<Drive> {
    (0..n).map(|i| open_drive(tag, i as i64)).collect()
}

/// The drives as the engine passes them around (`Option<Arc<dyn StorageAPI>>`).
pub fn apis(drives: &[Drive]) -> Vec<Option<Arc<dyn StorageAPI>>> {
    drives.iter().map(|drive| Some(drive.api())).collect()
}

pub fn is_err<T>(result: &anyhow::Result<T>, want: &s3lite_types::cmd::StorageError) -> bool {
    matches!(result, Err(error) if s3lite_errkit::has(error, want))
}

/// A valid version of `object` in a 4+2 set (the identity distribution, so drive `i` holds shard `i + 1`) with one part
/// of `size` bytes, written at `secs` seconds after the epoch.
pub fn version_of(object: &str, size: i64, secs: i64) -> FileInfo {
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
