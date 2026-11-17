//! Fixtures: the drive host and drives on unique temporary directories.
#![allow(dead_code, unused_imports)]
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::{Endpoint, NewEndpoint};
use s3lite_xl_storage::cmd::{newXLStorage, newXLStorageDiskIDCheck, xlStorage, xlStorageDiskIDCheck};
use s3lite_xl_storage::cmd::osMetrics;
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
    fn os_metrics(&self) -> &osMetrics {
        self.0.os_metrics()
    }
}

/// The system directory the fixtures pin: the upstream name of the volumes they build and compare with.
pub fn sys() -> SysDirs {
    SysDirs::new(".minio.sys").unwrap()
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

/// One-time setup of the test binary (idempotent).
pub fn init() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // the root registers the typed errors at bootstrap; without it a copied error degrades to its message
        s3lite_types::cmd::registerErrorCloners();
    });
}

/// What the tests give the streaming bitrot writers: the drive operation timeout (the config default is 30 s) and a
/// default shard pool.
pub fn shard_io() -> s3lite_erasure::cmd::ShardIo {
    s3lite_erasure::cmd::ShardIo::standalone(std::time::Duration::from_secs(30))
}

pub fn ctx() -> Ctx {
    init();
    Ctx::background()
}

/// A drive on a unique temporary directory, removed on drop.
pub struct Drive {
    pub dir: PathBuf,
    pub disk: Arc<xlStorageDiskIDCheck>,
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
    static N: AtomicUsize = AtomicUsize::new(0);
    let n = N.fetch_add(1, Ordering::SeqCst);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .subsec_nanos();
    std::env::temp_dir().join(format!("s3lite-er-it-{}-{}-{}-{}", tag, std::process::id(), n, nanos))
}

/// The endpoint of a local directory at the given position of the pool / set / drive layout.
pub fn endpoint(dir: &Path, pool: i64, set: i64, disk: i64) -> Endpoint {
    let mut ep = NewEndpoint(dir.to_str().unwrap()).expect("local endpoint");
    ep.PoolIdx = pool;
    ep.SetIdx = set;
    ep.DiskIdx = disk;
    ep
}

/// Opens an unformatted drive at position `disk` of set 0.
pub fn open_drive(tag: &str, disk: i64) -> Drive {
    init();
    let dir = unique_dir(tag);
    let xl = newXLStorage(endpoint(&dir, 0, 0, disk), false, drive_host(), sys()).expect("newXLStorage");
    Drive {
        dir,
        disk: newXLStorageDiskIDCheck(xl, false),
    }
}

/// `n` unformatted drives of one set.
pub fn open_drives(tag: &str, n: usize) -> Vec<Drive> {
    (0..n).map(|i| open_drive(tag, i as i64)).collect()
}

/// The drives as the engine passes them around (`Option<Arc<dyn StorageAPI>>`).
pub fn apis(drives: &[Drive]) -> Vec<Option<Arc<dyn StorageAPI>>> {
    drives.iter().map(|d| Some(d.api())).collect()
}

pub fn is_err<T>(r: &anyhow::Result<T>, want: &s3lite_types::cmd::StorageError) -> bool {
    matches!(r, Err(e) if s3lite_errkit::has(e, want))
}
