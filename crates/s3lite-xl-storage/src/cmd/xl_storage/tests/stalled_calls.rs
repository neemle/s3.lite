//! A call of a drive that stalls past the deadline goes on by itself after the caller was told that it failed. It must not
//! then put the xl.meta it had prepared over a newer one, and a stall after the commit of a delete must not fail it.
use super::*;
use crate::cmd::{OsMetrics, XlStorageDiskIDCheck, new_endpoint, new_xl_storage_disk_id_check};
use crate::host::{OsCall, XlStorageHost};
use s3lite_ports::cmd::storage_interface::StorageAPI;
use s3lite_ports::ports::storage::DeleteVersionOpts;
use std::time::Duration;
use std::sync::mpsc;

const NEWER: &str = "3f1c9a52-5d0e-4c7b-9a34-6b2f0d8e1c77";

/// The deadline of a call of the drive in these tests.
const DEADLINE: Duration = Duration::from_secs(2);

/// Holds back the first matching OS call once it is armed, until the test lets it go.
#[derive(Clone, Default)]
struct Stall(Arc<parking_lot::Mutex<Option<(OsCall, &'static str, mpsc::Receiver<()>)>>>);

impl Stall {
    fn arm(&self, call: OsCall, path_part: &'static str) -> mpsc::Sender<()> {
        let (release, held) = mpsc::channel();
        *self.0.lock() = Some((call, path_part, held));
        release
    }

    fn hold(&self, call: OsCall, path: &str) {
        let taken = self.0.lock().take_if(|(wanted, part, _)| *wanted == call && path.contains(*part));
        if let Some((_, _, held)) = taken {
            let _ = held.recv_timeout(Duration::from_secs(60));
        }
    }
}

struct StallingHost {
    bus: crate::host::TraceBus,
    os: OsMetrics,
    stall: Stall,
}

impl XlStorageHost for StallingHost {
    fn is_cicd(&self) -> bool {
        true
    }
    fn drive_max_timeout(&self) -> Duration {
        DEADLINE
    }
    fn trace(&self) -> crate::host::TraceBus {
        self.bus.clone()
    }
    fn os_metrics(&self) -> &OsMetrics {
        &self.os
    }
    fn os_fault(&self, call: OsCall, path: &str) -> Option<std::io::Error> {
        self.stall.hold(call, path);
        None
    }
}

struct Stalling {
    dir: std::path::PathBuf,
    storage: Arc<XlStorage>,
    checked: Arc<XlStorageDiskIDCheck>,
    stall: Stall,
}

impl Drop for Stalling {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A drive under the deadline of the drive, holding the object `obj` with a version whose payload is in `DATA_A`.
async fn stalling_drive(tag: &str) -> (Stalling, FileInfo) {
    let dir = std::env::temp_dir().join(format!("s3lite-xl-stall-{tag}-{}", std::process::id()));
    let stall = Stall::default();
    let host = StallingHost { bus: s3lite_kernel::domain::kernel::pubsub::new(8), os: OsMetrics::default(), stall: stall.clone() };
    let endpoint = new_endpoint(dir.to_str().unwrap()).unwrap();
    let storage = new_xl_storage(endpoint, false, Arc::new(host), SysDirs::new(".s3lite.sys").unwrap()).unwrap();
    storage.make_vol(&Ctx::background(), "photos").await.unwrap();
    let version = staged_upload("photos", "obj", VERSION_A, DATA_A);
    write(&storage, version.clone()).await;
    std::fs::create_dir_all(dir.join(format!("photos/obj/{DATA_A}"))).unwrap();
    std::fs::write(dir.join(format!("photos/obj/{DATA_A}/part.1")), b"data!").unwrap();
    let checked = new_xl_storage_disk_id_check(storage.clone(), false);
    (Stalling { dir, storage, checked, stall }, version)
}

async fn write(storage: &XlStorage, info: FileInfo) {
    let target = MetaTarget { origvolume: "", volume: "photos", path: "obj" };
    storage.write_metadata(&Ctx::background(), target, info).await.unwrap();
}

/// Lets the held call go and waits until it has finished with its staged xl.meta.
async fn resume(drive: &Stalling, release: mpsc::Sender<()>) {
    release.send(()).unwrap();
    let staged = drive.dir.join(".s3lite.sys/tmp");
    let files = || std::fs::read_dir(&staged).unwrap().flatten().filter(|entry| entry.path().is_file()).count();
    for _ in 0..600 {
        if files() == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(files(), 0, "the held call is over");
}

/// The options of an ordinary version delete.
fn keep_nothing() -> DeleteVersionOpts {
    DeleteVersionOpts { force_del_marker: false, opts: s3lite_types::cmd::DeleteOptions::default() }
}

fn meta_of(drive: &Stalling) -> Vec<u8> {
    std::fs::read(drive.dir.join("photos/obj/xl.meta")).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_metadata_write_that_outlives_its_deadline_does_not_undo_a_newer_one() {
    let (drive, _) = stalling_drive("write").await;
    let release = drive.stall.arm(OsCall::Fdatasync, ".s3lite.sys/tmp");
    let stale = inline_upload("photos", "obj", VERSION_B, &vec![7u8; 8192]);

    let timed_out = drive.checked.write_metadata(&Ctx::background(), String::new(), StoragePath::new("photos", "obj"), stale).await;
    write(&drive.storage, inline_upload("photos", "obj", NEWER, b"newer")).await;
    let newer = meta_of(&drive);
    resume(&drive, release).await;

    timed_out.unwrap_err();
    assert_eq!(meta_of(&drive), newer, "the abandoned write put its xl.meta over the newer one");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_delete_that_outlives_its_deadline_does_not_undo_a_newer_write() {
    let (drive, version) = stalling_drive("delete").await;
    write(&drive.storage, inline_upload("photos", "obj", VERSION_B, &vec![7u8; 8192])).await;
    let release = drive.stall.arm(OsCall::Fdatasync, ".s3lite.sys/tmp");

    let timed_out = drive.checked.delete_version(&Ctx::background(), StoragePath::new("photos", "obj"), version, keep_nothing()).await;
    write(&drive.storage, inline_upload("photos", "obj", NEWER, b"newer")).await;
    let newer = meta_of(&drive);
    resume(&drive, release).await;

    timed_out.unwrap_err();
    assert_eq!(meta_of(&drive), newer, "the abandoned delete put its xl.meta over the newer one");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_whose_data_move_stalls_after_the_commit_is_done_within_the_deadline() {
    let (drive, version) = stalling_drive("trash").await;
    let release = drive.stall.arm(OsCall::Rename, DATA_A);

    let deleted = drive.checked.delete_version(&Ctx::background(), StoragePath::new("photos", "obj"), version, keep_nothing()).await;
    let committed = !drive.dir.join("photos/obj/xl.meta").exists();
    let _ = release.send(());

    assert!(committed, "the version is out of the drive");
    deleted.unwrap();
}
