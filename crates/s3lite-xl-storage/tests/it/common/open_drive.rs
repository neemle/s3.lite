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
use crate::common::constants::{BUCKET, TEST_ENV};
use crate::common::drive::Drive;
use crate::common::drive_position::DrivePosition;

/// The host every drive of this binary is opened with.
pub fn env() -> &'static TestEnv {
    &TEST_ENV
}

/// [`TEST_ENV`] as the host handed to `newXLStorage`.
pub fn host() -> Arc<dyn XlStorageHost> {
    TEST_ENV.clone()
}

pub fn ctx() -> Ctx {
    Ctx::background()
}

fn unique_dir(tag: &str) -> PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .subsec_nanos();
    std::env::temp_dir().join(format!("s3lite-xl-it-{}-{}-{}-{}", tag, std::process::id(), n, nanos))
}

/// The endpoint of a local directory at the given position of the pool / set / drive layout.
pub fn endpoint(directory: &Path, pool: i64, set: i64, disk: i64) -> Endpoint {
    let mut ep = new_endpoint(directory.to_str().unwrap()).expect("local endpoint");
    ep.pool_idx = pool;
    ep.set_idx = set;
    ep.disk_idx = disk;
    ep
}

/// The system directory the fixtures of this binary pin (the upstream name: the volume layout of the reference
/// server).
pub fn sys() -> SysDirs {
    SysDirs::new(".s3lite.sys").unwrap()
}

/// Opens an unformatted drive (no `format.json`).
pub fn open_drive(tag: &str) -> Drive {
    open_drive_on(&TEST_ENV, tag)
}

/// [`open_drive`] on the given host instead of the shared one.
pub fn open_drive_on(host: &Arc<TestEnv>, tag: &str) -> Drive {
    open_at_on(host, unique_dir(tag), DrivePosition { pool: 0, set: 0, disk: 0 }, false)
}

pub fn open_at(directory: PathBuf, pool: i64, set: i64, disk: i64, cleanup: bool) -> Drive {
    open_at_on(&TEST_ENV, directory, DrivePosition { pool, set, disk }, cleanup)
}

/// [`open_at`] on the given host instead of the shared one.
pub fn open_at_on(host: &Arc<TestEnv>, directory: PathBuf, position: DrivePosition, cleanup: bool) -> Drive {
    let xl = new_xl_storage(endpoint(&directory, position.pool, position.set, position.disk), cleanup, host.clone(), sys()).expect("newXLStorage");
    let disk = new_xl_storage_disk_id_check(xl.clone(), false);
    Drive { dir: directory, xl, disk }
}

/// The `format.json` of a drive in a layout of `sets` (drive IDs per set), as the reference server
/// writes it.
pub fn format_json(this: &str, sets: &[&[&str]], algo: &str) -> String {
    let sets_json: Vec<String> = sets
        .iter()
        .map(|set| {
            format!(
                "[{}]",
                set.iter().map(|drive| format!("\"{drive}\"")).collect::<Vec<_>>().join(",")
            )
        })
        .collect();
    format!(
        concat!(
            "{{\"version\":\"1\",\"format\":\"xl\",\"id\":\"deployment-1\",",
            "\"xl\":{{\"version\":\"3\",\"this\":\"{this}\",\"sets\":[{}],\"distributionAlgo\":\"{algo}\"}}}}"
        ),
        sets_json.join(","),
        this = this,
        algo = algo
    )
}

/// Opens a drive whose `format.json` was written before the open (as after a restart).
pub fn open_formatted(tag: &str, format: &str, pool: i64, set: i64, disk: i64) -> anyhow::Result<Drive> {
    open_formatted_on(&TEST_ENV, tag, format, DrivePosition { pool, set, disk })
}

/// [`open_formatted`] on the given host instead of the shared one.
pub fn open_formatted_on(host: &Arc<TestEnv>, tag: &str, format: &str, position: DrivePosition) -> anyhow::Result<Drive> {
    let directory = unique_dir(tag);
    std::fs::create_dir_all(directory.join(".s3lite.sys")).unwrap();
    std::fs::write(directory.join(".s3lite.sys").join("format.json"), format).unwrap();
    let ep = endpoint(&directory, position.pool, position.set, position.disk);
    match new_xl_storage(ep, false, host.clone(), sys()) {
        Ok(xl) => {
            let disk = new_xl_storage_disk_id_check(xl.clone(), false);
            Ok(Drive { dir: directory, xl, disk })
        }
        Err(error) => {
            let _ = std::fs::remove_dir_all(&directory);
            Err(error)
        }
    }
}

/// True when `err` is the given storage error (the drive reports typed errors through `anyhow`).
pub fn is_storage_err(err: &anyhow::Error, want: &s3lite_types::cmd::StorageError) -> bool {
    s3lite_errkit::has(err, want)
}

/// An opened drive that has the volume [`BUCKET`].
pub async fn bucket_drive(tag: &str) -> Drive {
    let drive = open_drive(tag);
    drive.api().make_vol(&ctx(), BUCKET.to_string()).await.unwrap();
    drive
}

/// A version of `object` with one 1000-byte part (not inline), written at `secs` seconds after the epoch.
pub fn object_version(object: &str, version_id: &str, secs: i64) -> s3lite_types::cmd::FileInfo {
    let mut file_info = s3lite_types::cmd::new_file_info(object, 2, 2);
    file_info.volume = BUCKET.to_string();
    file_info.name = object.to_string();
    file_info.version_id = version_id.to_string();
    file_info.data_dir = uuid::Uuid::new_v4().to_string();
    file_info.size = 1000;
    file_info.mod_time = s3lite_time::Timestamp::from_secs_nanos(secs, 0);
    file_info.erasure.index = 1;
    file_info.parts = vec![s3lite_types::cmd::ObjectPartInfo {
        number: 1,
        size: 1000,
        actual_size: 1000,
        e_tag: "etag".into(),
        ..Default::default()
    }];
    file_info.metadata.insert("etag".to_string(), "0123456789abcdef".to_string());
    file_info
}

/// Writes the version through `WriteMetadata`.
pub async fn put_version(drive: &Drive, object: &str, file_info: s3lite_types::cmd::FileInfo) {
    drive.api()
        .write_metadata(&ctx(), String::new(), s3lite_ports::ports::storage::StoragePath::new(BUCKET, object), file_info)
        .await
        .unwrap();
}

/// Reads a version of `object` (empty ID: the latest) through `ReadVersion`.
pub async fn get_version(drive: &Drive, object: &str, version_id: &str) -> anyhow::Result<s3lite_types::cmd::FileInfo> {
    let loc = s3lite_ports::ports::storage::VersionLoc {
        origvolume: String::new(),
        path: s3lite_ports::ports::storage::StoragePath::new(BUCKET, object),
        version_id: version_id.to_string(),
    };
    drive.api().read_version(&ctx(), loc, s3lite_types::reloc::xl_consts::ReadOptions::default()).await
}

/// Stages `bytes` as part 1 of the data dir of `file_info` below `.<vendor>.sys/tmp/<stage>`.
pub async fn stage_data(drive: &Drive, stage: &str, file_info: &s3lite_types::cmd::FileInfo, bytes: &[u8]) {
    let mut reader = bytes;
    let source = s3lite_ports::ports::storage::FileSource { size: bytes.len() as i64, reader: &mut reader };
    let path = s3lite_ports::ports::storage::StoragePath::new(".s3lite.sys/tmp", format!("{stage}/{}/part.1", file_info.data_dir));
    drive.api().create_file(&ctx(), String::new(), path, source).await.unwrap();
}

/// The move of the staged object `stage` to `object` of [`BUCKET`].
pub fn staged_move(stage: &str, object: &str) -> s3lite_ports::ports::storage::RenameMove {
    use s3lite_ports::ports::storage::{RenameMove, StoragePath};
    RenameMove { src: StoragePath::new(".s3lite.sys/tmp", stage), dst: StoragePath::new(BUCKET, object) }
}

/// Stages and commits `file_info` (with 1000 bytes of data) as `object`.
pub async fn rename_in(drive: &Drive, stage: &str, object: &str, file_info: &s3lite_types::cmd::FileInfo) -> anyhow::Result<s3lite_types::cmd::RenameDataResp> {
    stage_data(drive, stage, file_info, &[7u8; 1000]).await;
    drive.api().rename_data(&ctx(), staged_move(stage, object), file_info.clone(), Default::default()).await
}
