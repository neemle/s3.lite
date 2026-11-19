//! Fixtures: a test host (one per test binary, handed to every drive) and drives on unique temporary directories.
#![allow(dead_code, unused_imports)]
use async_trait::async_trait;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use std::sync::LazyLock;
use s3lite_ctx::Ctx;
pub use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::{Endpoint, new_endpoint};
use s3lite_types::reloc::erasure::WalkDirOptions;
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_xl_storage::cmd::{new_xl_storage, new_xl_storage_disk_id_check, XlStorage, XlStorageDiskIDCheck};
use s3lite_xl_storage::cmd::OsMetrics;
use s3lite_xl_storage::host::{NsScanRequest, TraceBus, WalkDirWriter, XlStorageHost};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// The host of every drive of this binary: CI mode (the temporary directory may sit on the root disk), a node
/// name, one shared trace bus and recording engine hooks.
pub struct TestEnv {
    pub bus: TraceBus,
    pub os: OsMetrics,
    pub scans: AtomicUsize,
    pub walks: AtomicUsize,
    pub migrations: Mutex<Vec<String>>,
    pub cleanups: Mutex<Vec<String>>,
    pub panic_in_scanner: AtomicBool,
    pub panic_in_walker: AtomicBool,
}

#[async_trait]
impl XlStorageHost for TestEnv {
    fn is_cicd(&self) -> bool {
        true
    }
    fn local_node_name(&self) -> String {
        "node-1".to_string()
    }
    fn trace(&self) -> TraceBus {
        self.bus.clone()
    }
    fn os_metrics(&self) -> &OsMetrics {
        &self.os
    }
    fn get_byte_buffer(&self, cap: usize) -> Vec<u8> {
        let mut buffer = Vec::with_capacity(cap.max(64));
        buffer.push(0xAB); // a recycled pool buffer may hold stale bytes; callers must clear it
        buffer
    }
    async fn ns_scanner(
        &self,
        disk: &Arc<XlStorage>,
        _ctx: &Ctx,
        request: NsScanRequest,
    ) -> anyhow::Result<DataUsageCache> {
        self.scans.fetch_add(1, Ordering::SeqCst);
        if self.panic_in_scanner.load(Ordering::SeqCst) {
            panic!("scanner boom");
        }
        // The scan count of the drive is visible to the hook while it runs.
        assert_eq!(
            disk.scanning.load(Ordering::SeqCst),
            1,
            "the drive counts a scan in progress while the hook runs"
        );
        drop(request.updates);
        Ok(request.cache)
    }
    async fn walk_dir(&self, _: &XlStorage, _: &Ctx, _opts: WalkDirOptions, wr: WalkDirWriter) -> anyhow::Result<()> {
        self.walks.fetch_add(1, Ordering::SeqCst);
        if self.panic_in_walker.load(Ordering::SeqCst) {
            panic!("walker boom");
        }
        drop(wr);
        Ok(())
    }
    fn format_migrate(&self, export: &str, sys_dirs: &SysDirs) -> anyhow::Result<(Vec<u8>, std::fs::Metadata)> {
        self.migrations.lock().unwrap().push(export.to_string());
        let path = Path::new(export).join(sys_dirs.meta()).join("format.json");
        let data = std::fs::read(&path)?;
        Ok((data, std::fs::metadata(&path)?))
    }
    fn cleanup_tmp(&self, disk_path: &str, _sys: &SysDirs) {
        self.cleanups.lock().unwrap().push(disk_path.to_string());
    }
}

impl TestEnv {
    /// A host of its own. A test that counts hook calls, listens on the trace bus or flips the panic flags needs one:
    /// the counters, the bus and the flags of [`TEST_ENV`] are shared by every test running in parallel.
    pub fn new() -> Arc<TestEnv> {
        Arc::new(TestEnv {
            bus: s3lite_kernel::domain::kernel::pubsub::new(8),
            os: OsMetrics::default(),
            scans: AtomicUsize::new(0),
            walks: AtomicUsize::new(0),
            migrations: Mutex::new(Vec::new()),
            cleanups: Mutex::new(Vec::new()),
            panic_in_scanner: AtomicBool::new(false),
            panic_in_walker: AtomicBool::new(false),
        })
    }
}

pub static TEST_ENV: LazyLock<Arc<TestEnv>> = LazyLock::new(TestEnv::new);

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

/// A drive on a unique temporary directory, removed on drop.
pub struct Drive {
    pub dir: PathBuf,
    pub xl: Arc<XlStorage>,
    pub disk: Arc<XlStorageDiskIDCheck>,
}

impl Drop for Drive {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Drive {
    pub fn path(&self, rel: &str) -> PathBuf {
        self.dir.join(rel)
    }
    pub fn api(&self) -> &dyn StorageAPI {
        &*self.disk
    }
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

/// The system directory the fixtures of this binary pin (the upstream name: the volume layout of the Go server).
pub fn sys() -> SysDirs {
    SysDirs::new(".minio.sys").unwrap()
}

/// Where a drive sits in the pool / set / drive layout of a deployment.
#[derive(Clone, Copy, Debug)]
pub struct DrivePosition {
    pub pool: i64,
    pub set: i64,
    pub disk: i64,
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

/// The `format.json` of a drive in a layout of `sets` (drive IDs per set), as the Go server writes it.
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
    std::fs::create_dir_all(directory.join(".minio.sys")).unwrap();
    std::fs::write(directory.join(".minio.sys").join("format.json"), format).unwrap();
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

// ---- objects: versions and staged data on a drive with one volume ----

pub const BUCKET: &str = "bucket-a";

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

/// Stages `bytes` as part 1 of the data dir of `file_info` below `.minio.sys/tmp/<stage>`.
pub async fn stage_data(drive: &Drive, stage: &str, file_info: &s3lite_types::cmd::FileInfo, bytes: &[u8]) {
    let mut reader = bytes;
    let source = s3lite_ports::ports::storage::FileSource { size: bytes.len() as i64, reader: &mut reader };
    let path = s3lite_ports::ports::storage::StoragePath::new(".minio.sys/tmp", format!("{stage}/{}/part.1", file_info.data_dir));
    drive.api().create_file(&ctx(), String::new(), path, source).await.unwrap();
}

/// The move of the staged object `stage` to `object` of [`BUCKET`].
pub fn staged_move(stage: &str, object: &str) -> s3lite_ports::ports::storage::RenameMove {
    use s3lite_ports::ports::storage::{RenameMove, StoragePath};
    RenameMove { src: StoragePath::new(".minio.sys/tmp", stage), dst: StoragePath::new(BUCKET, object) }
}

/// Stages and commits `file_info` (with 1000 bytes of data) as `object`.
pub async fn rename_in(drive: &Drive, stage: &str, object: &str, file_info: &s3lite_types::cmd::FileInfo) -> anyhow::Result<s3lite_types::cmd::RenameDataResp> {
    stage_data(drive, stage, file_info, &[7u8; 1000]).await;
    drive.api().rename_data(&ctx(), staged_move(stage, object), file_info.clone(), Default::default()).await
}
