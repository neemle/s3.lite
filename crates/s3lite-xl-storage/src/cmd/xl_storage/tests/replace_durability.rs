//! A change that used to be flushed into xl.meta itself now replaces the file, so it is durable only once the directory
//! that holds the new name is flushed too: before the call answers, and before any data the old xl.meta named moves.
use super::*;
use crate::cmd::{OsMetrics, new_endpoint};
use crate::host::{OsCall, XlStorageHost};

/// The host of a drive that notes every OS call it is asked about, and can fail the flush of the object's directory.
#[derive(Default)]
struct Noted {
    calls: parking_lot::Mutex<Vec<(OsCall, String)>>,
    fail_directory_flush: std::sync::atomic::AtomicBool,
}

struct RecordingHost {
    bus: crate::host::TraceBus,
    os: OsMetrics,
    noted: Arc<Noted>,
}

impl XlStorageHost for RecordingHost {
    fn is_cicd(&self) -> bool {
        true
    }
    fn trace(&self) -> crate::host::TraceBus {
        self.bus.clone()
    }
    fn os_metrics(&self) -> &OsMetrics {
        &self.os
    }
    fn os_fault(&self, call: OsCall, path: &str) -> Option<std::io::Error> {
        self.noted.calls.lock().push((call, path.to_string()));
        let fail = self.noted.fail_directory_flush.load(std::sync::atomic::Ordering::SeqCst);
        (fail && is_directory_flush(call, path)).then(|| std::io::Error::from_raw_os_error(libc::EIO))
    }
}

fn is_directory_flush(call: OsCall, path: &str) -> bool {
    call == OsCall::Fdatasync && path.ends_with("photos/obj")
}

struct Recording {
    dir: std::path::PathBuf,
    storage: Arc<XlStorage>,
    noted: Arc<Noted>,
}

impl Drop for Recording {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Recording {
    /// A drive with the object `obj`: a version with its payload in `DATA_A` and a second one stored inline.
    async fn new(tag: &str) -> (Self, FileInfo) {
        let dir = std::env::temp_dir().join(format!("s3lite-xl-durable-{tag}-{}", std::process::id()));
        let noted = Arc::new(Noted::default());
        let host = RecordingHost { bus: s3lite_kernel::domain::kernel::pubsub::new(8), os: OsMetrics::default(), noted: noted.clone() };
        let endpoint = new_endpoint(dir.to_str().unwrap()).unwrap();
        let storage = new_xl_storage(endpoint, false, Arc::new(host), SysDirs::new(".s3lite.sys").unwrap()).unwrap();
        storage.make_vol(&Ctx::background(), "photos").await.unwrap();
        let drive = Self { dir, storage, noted };
        let version = staged_upload("photos", "obj", VERSION_A, DATA_A);
        drive.write(version.clone()).await.unwrap();
        std::fs::create_dir_all(drive.dir.join(format!("photos/obj/{DATA_A}"))).unwrap();
        std::fs::write(drive.dir.join(format!("photos/obj/{DATA_A}/part.1")), b"data!").unwrap();
        drive.write(inline_upload("photos", "obj", VERSION_B, b"inline")).await.unwrap();
        (drive, version)
    }

    async fn write(&self, info: FileInfo) -> crate::prelude::Result<()> {
        let target = MetaTarget { origvolume: "", volume: "photos", path: "obj" };
        self.storage.write_metadata(&Ctx::background(), target, info).await
    }

    fn start(&self, fail_directory_flush: bool) {
        self.noted.calls.lock().clear();
        self.noted.fail_directory_flush.store(fail_directory_flush, std::sync::atomic::Ordering::SeqCst);
    }

    /// Where in the calls since `start` the staged xl.meta took its name, and where the directory was flushed after it.
    fn replaced_then_flushed(&self) -> (usize, usize) {
        let calls = self.noted.calls.lock();
        let renamed = calls.iter().position(|(call, path)| *call == OsCall::Rename && path.contains(".s3lite.sys/tmp"));
        let renamed = renamed.expect("the staged xl.meta was renamed into place");
        let flushed = calls.iter().skip(renamed).position(|(call, path)| is_directory_flush(*call, path));
        (renamed, renamed + flushed.expect("the directory of the object was flushed after the rename"))
    }

    fn put_stale_inline_data(&self) {
        std::fs::write(self.dir.join("photos/obj/xl.meta"), meta_with_stale_inline(&self.storage, b"hello")).unwrap();
    }
}

#[tokio::test]
async fn a_metadata_write_flushes_the_directory_after_the_new_xl_meta_takes_its_name() {
    let (drive, version) = Recording::new("write").await;
    drive.start(false);

    drive.write(version).await.unwrap();

    drive.replaced_then_flushed();
}

#[tokio::test]
async fn a_bulk_version_delete_flushes_the_directory_before_it_moves_the_data() {
    let (drive, version) = Recording::new("bulk").await;
    drive.start(false);

    drive.storage.delete_file_versions(&Ctx::background(), "photos", "obj", &[version]).await.unwrap();

    let (_, flushed) = drive.replaced_then_flushed();
    let moved = drive.noted.calls.lock().iter().position(|(call, path)| *call == OsCall::Rename && path.contains(DATA_A));
    assert!(moved.expect("the data of the version was moved") > flushed, "the data moved before the new name was durable");
}

#[tokio::test]
async fn cleaning_stale_inline_data_flushes_the_directory_after_the_rename() {
    let (drive, _) = Recording::new("clean").await;
    drive.put_stale_inline_data();
    drive.start(false);

    drive.storage.clean_abandoned_data(&Ctx::background(), "photos", "obj").await.unwrap();

    drive.replaced_then_flushed();
}

#[tokio::test]
async fn a_metadata_write_reports_a_directory_that_cannot_be_flushed() {
    let (drive, version) = Recording::new("write-fails").await;
    drive.start(true);

    drive.write(version).await.unwrap_err();
}

#[tokio::test]
async fn a_bulk_version_delete_that_cannot_flush_the_directory_reports_it_and_keeps_the_data() {
    let (drive, version) = Recording::new("bulk-fails").await;
    drive.start(true);

    drive.storage.delete_file_versions(&Ctx::background(), "photos", "obj", &[version]).await.unwrap_err();

    assert!(drive.dir.join(format!("photos/obj/{DATA_A}/part.1")).exists(), "data moved although the change may not last");
}

#[tokio::test]
async fn cleaning_reports_a_directory_that_cannot_be_flushed() {
    let (drive, _) = Recording::new("clean-fails").await;
    drive.put_stale_inline_data();
    drive.start(true);

    drive.storage.clean_abandoned_data(&Ctx::background(), "photos", "obj").await.unwrap_err();
}
