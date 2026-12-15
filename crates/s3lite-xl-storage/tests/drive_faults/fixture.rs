//! A host whose operating system fails on cue, and a drive with one committed object.
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::ports::storage::{FileSource, RenameMove, StorageAPI, StoragePath};
use s3lite_types::cmd::{FileInfo, ObjectPartInfo, new_endpoint, new_file_info};
use s3lite_xl_storage::cmd::{OsMetrics, XlStorageDiskIDCheck, new_xl_storage, new_xl_storage_disk_id_check};
use s3lite_xl_storage::host::{DefaultXlStorageHost, OsCall, TraceBus, XlStorageHost};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const BUCKET: &str = "bucket";
pub const FIRST: &str = "11111111-1111-4111-8111-111111111111";
pub const SECOND: &str = "22222222-2222-4222-8222-222222222222";

/// The call of one kind that fails: the one after `after` that succeed.
#[derive(Clone, Copy)]
pub struct Plan {
    pub call: OsCall,
    pub after: usize,
    /// The errno it fails with.
    pub errno: i32,
}

#[derive(Default)]
pub struct Switches {
    pub plan: Mutex<Option<Plan>>,
    pub seen: AtomicUsize,
    pub fired: AtomicBool,
}

pub struct FaultyHost {
    base: DefaultXlStorageHost,
    switches: Switches,
    /// O_DIRECT and filesystem sync, which take their own paths through the writers.
    direct_and_sync: bool,
}

impl FaultyHost {
    pub fn new(direct_and_sync: bool) -> Arc<Self> {
        Arc::new(Self { base: DefaultXlStorageHost::new(), switches: Switches::default(), direct_and_sync })
    }

    pub fn arm(&self, plan: Plan) {
        self.switches.seen.store(0, Ordering::SeqCst);
        self.switches.fired.store(false, Ordering::SeqCst);
        *self.switches.plan.lock().unwrap() = Some(plan);
    }

    /// Stops injecting; whether the planned failure happened.
    pub fn disarm(&self) -> bool {
        *self.switches.plan.lock().unwrap() = None;
        self.switches.fired.load(Ordering::SeqCst)
    }
}

impl XlStorageHost for FaultyHost {
    fn is_cicd(&self) -> bool {
        true
    }
    fn trace(&self) -> TraceBus {
        self.base.trace()
    }
    fn os_metrics(&self) -> &OsMetrics {
        self.base.os_metrics()
    }
    fn odirect_enabled(&self) -> bool {
        self.direct_and_sync
    }
    fn fs_osync(&self) -> bool {
        self.direct_and_sync
    }
    fn drive_max_timeout(&self) -> Duration {
        Duration::from_secs(60)
    }
    fn os_fault(&self, call: OsCall, _path: &str) -> Option<std::io::Error> {
        let plan = (*self.switches.plan.lock().unwrap())?;
        if plan.call != call || self.switches.seen.fetch_add(1, Ordering::SeqCst) != plan.after {
            return None;
        }
        self.switches.fired.store(true, Ordering::SeqCst);
        Some(std::io::Error::from_raw_os_error(plan.errno))
    }
}

pub fn ctx() -> Ctx {
    Ctx::background()
}

pub fn sys() -> SysDirs {
    SysDirs::new(".s3lite.sys").unwrap()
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
    pub fn api(&self) -> &dyn StorageAPI {
        &*self.disk
    }
}

pub fn open(host: Arc<dyn XlStorageHost>, monitored: bool) -> Drive {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let number = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("s3lite-xl-faults-{}-{number}", std::process::id()));
    let endpoint = new_endpoint(dir.to_str().unwrap()).expect("local endpoint");
    let storage = new_xl_storage(endpoint, false, host, sys()).expect("drive");
    let disk = new_xl_storage_disk_id_check(storage, monitored);
    Drive { dir, disk }
}

/// A version of `object` with one 1000-byte part that is not inline.
pub fn version(object: &str, id: &str, seconds: i64) -> FileInfo {
    let mut info = new_file_info(object, 2, 2);
    info.volume = BUCKET.to_string();
    info.name = object.to_string();
    info.version_id = id.to_string();
    info.data_dir = id.replace('4', "5");
    info.size = 1000;
    info.mod_time = s3lite_time::Timestamp::from_secs_nanos(seconds, 0);
    info.erasure.index = 1;
    info.parts = vec![ObjectPartInfo { number: 1, size: 1000, actual_size: 1000, e_tag: "etag".into(), ..Default::default() }];
    info.metadata.insert("etag".to_string(), format!("etag-{seconds}"));
    info
}

/// Stages the data of `info` below the temporary volume and gives the move that commits it as its object.
pub async fn stage(drive: &Drive, info: &FileInfo) -> anyhow::Result<RenameMove> {
    let bytes = [7u8; 1000];
    let mut reader = &bytes[..];
    let path = StoragePath::new(".s3lite.sys/tmp", format!("stage-{}/{}/part.1", info.version_id, info.data_dir));
    let source = FileSource { size: 1000, reader: &mut reader };
    drive.api().create_file(&ctx(), String::new(), path, source).await?;
    Ok(RenameMove {
        src: StoragePath::new(".s3lite.sys/tmp", format!("stage-{}", info.version_id)),
        dst: StoragePath::new(BUCKET, info.name.clone()),
    })
}

/// A drive with the bucket, the object `obj` in its first version and the file `notes`.
pub async fn committed(host: Arc<FaultyHost>) -> Drive {
    let drive = open(host, false);
    drive.api().make_vol(&ctx(), BUCKET.to_string()).await.unwrap();
    let first = version("obj", FIRST, 100);
    let mv = stage(&drive, &first).await.unwrap();
    drive.api().rename_data(&ctx(), mv, first, Default::default()).await.unwrap();
    drive.api().write_all(&ctx(), BUCKET.to_string(), "notes".to_string(), b"before".to_vec()).await.unwrap();
    drive
}
