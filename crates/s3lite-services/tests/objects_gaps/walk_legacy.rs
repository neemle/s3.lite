//! The walk of a drive of the legacy layout (its format says CRCMOD): the objects it keeps as `xl.json` are listed too, and what
//! a walk does with a metadata file that cannot be read (a cut one, one that is not a file at all).
use crate::prelude::*;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_metacache::cmd::new_metacache_reader;
use s3lite_types::reloc::erasure::WalkDirOptions;
use s3lite_xl_storage::cmd::{new_xl_storage, new_xl_storage_disk_id_check};
use s3lite_xl_storage::host::XlStorageHost;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const BUCKET: &str = "bkt";

struct Legacy {
    drive: Arc<dyn StorageAPI>,
    directory: PathBuf,
}

impl Drop for Legacy {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

/// One drive of a set of one whose format file says that the layout is the legacy one.
async fn legacy_drive(tag: &str, algorithm: &str) -> Legacy {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
    let directory = std::env::temp_dir().join(format!("s3lite-legacy-{tag}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(directory.join(".s3lite.sys")).unwrap();
    let format = format!("{{\"version\":\"1\",\"format\":\"xl\",\"id\":\"deployment-1\",\"xl\":{{\"version\":\"3\",\"this\":\"disk-0\",\"sets\":[[\"disk-0\"]],\"distributionAlgo\":\"{algorithm}\"}}}}");
    std::fs::write(directory.join(".s3lite.sys").join("format.json"), format).unwrap();
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    app.cells.rt.is_cicd.store(true, std::sync::atomic::Ordering::SeqCst);
    let mut endpoint = new_endpoint(directory.to_str().unwrap()).expect("local endpoint");
    (endpoint.pool_idx, endpoint.set_idx, endpoint.disk_idx) = (0, 0, 0);
    let host: Arc<dyn XlStorageHost> = Arc::new(RootXlStorageHost::of(app));
    let sys_dirs = SysDirs::new(".s3lite.sys").unwrap();
    let drive = new_xl_storage_disk_id_check(new_xl_storage(endpoint, false, host, sys_dirs).expect("a drive"), false);
    drive.set_disk_id("disk-0");
    for volume in [BUCKET, ".s3lite.sys/multipart", ".s3lite.sys/tmp"] {
        let _ = drive.make_vol(&Ctx::background(), volume.to_string()).await;
    }
    Legacy { drive, directory }
}

fn plant(directory: &Path, relative: &str, content: &[u8]) {
    let path = directory.join(BUCKET).join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

/// A name that is listed as a file and cannot be read.
fn plant_unreadable(directory: &Path, relative: &str) {
    let path = directory.join(BUCKET).join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(directory.join("nowhere"), path).unwrap();
}

async fn walk(drive: &Arc<dyn StorageAPI>, base_dir: &str) -> (Vec<(String, bool)>, anyhow::Result<()>) {
    let mut bytes: Vec<u8> = Vec::new();
    let options = WalkDirOptions { bucket: BUCKET.to_string(), base_dir: base_dir.to_string(), recursive: true, ..Default::default() };
    let outcome = drive.walk_dir(&Ctx::background(), options, &mut bytes).await;
    let mut reader = new_metacache_reader(Box::new(Cursor::new(bytes)));
    let mut entries = Vec::new();
    while let Ok(entry) = reader.next() {
        entries.push((entry.name.clone(), !entry.metadata.is_empty()));
    }
    (entries, outcome)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_legacy_drive_lists_the_objects_that_it_keeps_as_xl_json() {
    let legacy = legacy_drive("objects", "CRCMOD").await;
    plant(&legacy.directory, "old/xl.json", br#"{"version":"1.0.2","format":"xl"}"#);
    plant(&legacy.directory, "deep/er/xl.json", br#"{"version":"1.0.2","format":"xl"}"#);
    plant(&legacy.directory, "root/xl.json", br#"{"version":"1.0.2","format":"xl"}"#);
    plant_unreadable(&legacy.directory, "dangling/xl.json");
    plant_unreadable(&legacy.directory, "dangling/other");

    let (entries, outcome) = walk(&legacy.drive, "").await;
    assert!(outcome.is_ok(), "{outcome:?}");
    let named = |name: &str| entries.iter().any(|(entry, has_metadata)| entry == name && *has_metadata);
    assert!(named("old") || named("old/"), "{entries:?}");
    assert!(named("deep/er") || named("deep/er/"), "{entries:?}");

    // the object itself is the directory that is walked: its xl.json is the root object
    let (inside, outcome) = walk(&legacy.drive, "root/").await;
    assert!(outcome.is_ok(), "{outcome:?}");
    assert!(inside.iter().any(|(_, has_metadata)| *has_metadata), "{inside:?}");

    // a metadata file of the root that is listed as a file and cannot be read is skipped
    let (skipped, outcome) = walk(&legacy.drive, "dangling/").await;
    assert!(outcome.is_ok(), "{outcome:?}");
    assert!(skipped.iter().all(|(_, has_metadata)| !*has_metadata), "{skipped:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_xl_meta_of_the_root_that_is_cut_or_cannot_be_read_is_skipped() {
    let legacy = legacy_drive("cut", "SIPMOD+PARITY").await;
    plant(&legacy.directory, "cut/xl.meta", b"X");
    plant(&legacy.directory, "empty/xl.meta", b"");
    plant_unreadable(&legacy.directory, "dangling/xl.meta");
    plant(&legacy.directory, "old/xl.json", br#"{"version":"1.0.2","format":"xl"}"#);

    for base_dir in ["cut", "empty", "dangling", "old", "old/", ""] {
        let (_, outcome) = walk(&legacy.drive, base_dir).await;
        assert!(outcome.is_ok(), "{base_dir}: {outcome:?}");
    }
}

/// A writer that refuses everything: the reader of the walk is gone before the first entry.
struct Refusing;

impl tokio::io::AsyncWrite for Refusing {
    fn poll_write(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>, _: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
        std::task::Poll::Ready(Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "the reader is gone")))
    }

    fn poll_flush(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "the reader is gone")))
    }

    fn poll_shutdown(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_walk_of_an_invalid_volume_or_for_a_reader_that_is_gone_fails() {
    let legacy = legacy_drive("refused", "SIPMOD+PARITY").await;
    plant(&legacy.directory, "obj/xl.meta", b"meta");
    let options = |bucket: &str| WalkDirOptions { bucket: bucket.to_string(), base_dir: String::new(), recursive: true, ..Default::default() };
    for bucket in ["", "..", "no-such-volume"] {
        let mut bytes: Vec<u8> = Vec::new();
        let outcome = legacy.drive.walk_dir(&Ctx::background(), options(bucket), &mut bytes).await;
        assert!(outcome.is_err(), "{bucket:?}: {outcome:?}");
    }
    let outcome = legacy.drive.walk_dir(&Ctx::background(), options(BUCKET), &mut Refusing).await;
    assert!(outcome.is_err(), "{outcome:?}");
}
