//! The name an upload id decodes to is one plain path segment; any other id names no upload.

use super::super::*;
use super::upload_lifecycle_tests::{BUCKET, OBJECT, erasure_set, upload_body};
use crate::domain::kernel::sysdirs::SysDirs;
use base64::Engine as _;
use s3lite_types::cmd::{Endpoint, new_endpoint};
use s3lite_xl_storage::cmd::{OsMetrics, new_xl_storage, new_xl_storage_disk_id_check};
use s3lite_xl_storage::host::{DefaultXlStorageHost, TraceBus, XlStorageHost};
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn id_of(name: &str) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(format!("deployment-1.{name}"))
}

fn unknown<T>(result: &crate::prelude::Result<T>) -> bool {
    result.as_ref().err().is_some_and(|error| s3lite_errkit::find::<_, InvalidUploadID>(error).is_some())
}

/// Written past the capture of the test harness, so a run that never ends still shows where it stands.
fn mark(step: &str) {
    use std::io::Write as _;
    let test = std::thread::current().name().unwrap_or_default().to_string();
    let _ = writeln!(std::io::stderr(), "TRACE {test}: {step}");
}

/// The name, state and kernel wait point of every thread of this process.
fn threads() -> String {
    let read = |task: &Path, file: &str| std::fs::read_to_string(task.join(file)).unwrap_or_default();
    let tasks = std::fs::read_dir("/proc/self/task").into_iter().flatten().flatten();
    let line = |task: PathBuf| format!("{} | {} | {}", read(&task, "comm").trim(), read(&task, "stat"), read(&task, "wchan"));
    tasks.map(|task| line(task.path())).collect::<Vec<_>>().join("\n")
}

fn watchdog() {
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(150));
        mark(&format!("watchdog\n{}", threads()));
        std::process::abort();
    });
}

/// An operation that does not come back has not answered that there is no such upload either.
async fn bounded<T>(step: &str, operation: impl std::future::Future<Output = crate::prelude::Result<T>>) -> crate::prelude::Result<T> {
    let limit = std::time::Duration::from_secs(10);
    mark(&format!("{step} begins"));
    let result = tokio::time::timeout(limit, operation).await.unwrap_or_else(|elapsed| Err(elapsed.into()));
    mark(&format!("{step} ends: {:?}", result.as_ref().err().map(ToString::to_string)));
    result
}

/// The operations that did not answer the id with "no such upload".
async fn accepted_by(set: &ErasureObjects, upload_id: &str) -> Vec<&'static str> {
    let upload = UploadRef::new(BUCKET, OBJECT, upload_id);
    let page = PartsPage { max_parts: 10, part_number_marker: 0 };
    let info = unknown(&bounded("info", set.get_multipart_info(BUCKET, OBJECT, upload_id, ObjectOptions::default())).await);
    let listed = unknown(&bounded("list parts", set.list_object_parts(upload, page, ObjectOptions::default())).await);
    let part = PartRef { upload, part_id: 1 };
    let stored = bounded("put part", set.put_object_part(part, &mut upload_body(b"photo"), ObjectOptions::default())).await;
    let put = unknown(&stored);
    let e_tag = stored.map(|part| part.e_tag).unwrap_or_default();
    let parts = [CompletePart { part_number: 1, e_tag, ..Default::default() }];
    let completed = unknown(&bounded("complete", set.complete_multipart_upload(upload, &parts, ObjectOptions::default())).await);
    let aborted = unknown(&bounded("abort", set.abort_multipart_upload(BUCKET, OBJECT, upload_id, ObjectOptions::default())).await);
    let refused = [("info", info), ("list parts", listed), ("put part", put), ("complete", completed), ("abort", aborted)];
    refused.into_iter().filter(|(_, refused)| !refused).map(|(operation, _)| operation).collect()
}

/// What accepts the id of `name` when upload metadata waits where the name leads, so only the check of the id can refuse.
async fn accepted_with_metadata_at(name: &str) -> Vec<&'static str> {
    mark(&format!("name {name:?}"));
    let ctx = Ctx::background();
    let (set, drives) = erasure_set();
    let started = set.new_multipart_upload(BUCKET, OBJECT, ObjectOptions::default()).await.unwrap();
    let real = set.get_upload_id_dir(BUCKET, OBJECT, &started.upload_id);
    let id = id_of(name);
    let path = set.get_upload_id_dir(BUCKET, OBJECT, &id);
    for drive in &drives {
        let meta = drive.metadata(set.sys().multipart(), &real).unwrap();
        drive.write_metadata(&ctx, BUCKET.into(), StoragePath::new(set.sys().multipart(), &path), meta).await.unwrap();
    }
    accepted_by(&set, &id).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_upload_id_names_one_plain_segment() {
    watchdog();
    let mut accepted = Vec::new();
    for name in ["", ".", "..", "../sibling", "../../elsewhere", "nested/name", "./name", "nested\\name", "nul\0name"] {
        accepted.push((name, accepted_with_metadata_at(name).await));
    }
    mark("all names done");
    accepted.retain(|(_, operations)| !operations.is_empty());
    assert!(accepted.is_empty(), "accepted: {accepted:?}");
}

const DRIVES: usize = 4;
const OTHER_VOLUME: &str = "reports";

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

struct Directories(Vec<PathBuf>);

impl Drop for Directories {
    fn drop(&mut self) {
        for directory in &self.0 {
            let _ = std::fs::remove_dir_all(directory);
        }
    }
}

fn endpoint(directory: &Path, disk: i64) -> Endpoint {
    let mut endpoint = new_endpoint(directory.to_str().unwrap()).expect("local endpoint");
    endpoint.pool_idx = 0;
    endpoint.set_idx = 0;
    endpoint.disk_idx = disk;
    endpoint
}

async fn formatted_drive(directory: &Path, index: usize, sys_dirs: &SysDirs) -> Arc<dyn StorageAPI> {
    let ids: Vec<String> = (0..DRIVES).map(|drive| format!("\"disk-{drive}\"")).collect();
    let format = format!(
        "{{\"version\":\"1\",\"format\":\"xl\",\"id\":\"deployment-1\",\"xl\":{{\"version\":\"3\",\"this\":\"disk-{index}\",\"sets\":[[{}]],\"distributionAlgo\":\"SIPMOD+PARITY\"}}}}",
        ids.join(",")
    );
    std::fs::create_dir_all(directory.join(".s3lite.sys")).unwrap();
    std::fs::write(directory.join(".s3lite.sys").join("format.json"), format).unwrap();
    let host: Arc<dyn XlStorageHost> = Arc::new(DriveHost(DefaultXlStorageHost::new()));
    let drive = new_xl_storage(endpoint(directory, index as i64), false, host, sys_dirs.clone()).expect("a drive");
    let disk = new_xl_storage_disk_id_check(drive, false);
    disk.set_disk_id(&format!("disk-{index}"));
    for volume in [BUCKET, OTHER_VOLUME, ".s3lite.sys/multipart"] {
        let _ = disk.make_vol(&Ctx::background(), volume.to_string()).await; // the system volumes may exist already
    }
    disk
}

/// Every path below the directory, sorted.
fn tree(directory: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(directory).into_iter().flatten().flatten() {
        found.extend(tree(&entry.path()));
        found.push(entry.path());
    }
    found.sort();
    found
}

/// An erasure set on formatted temporary directories.
async fn set_on_directories() -> (ErasureObjects, Vec<Arc<dyn StorageAPI>>, Directories) {
    let sys_dirs = SysDirs::new(".s3lite.sys").unwrap();
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
    let (mut directories, mut disks) = (Directories(Vec::new()), Vec::new());
    for index in 0..DRIVES {
        let name = format!("s3lite-upload-segment-{}-{nanos}-{index}", std::process::id());
        let directory = std::env::temp_dir().join(name);
        disks.push(formatted_drive(&directory, index, &sys_dirs).await);
        directories.0.push(directory);
    }
    let held: Vec<_> = disks.iter().cloned().map(Some).collect();
    let set = ErasureObjects {
        set_drive_count: DRIVES,
        default_parity_count: 2,
        set_index: 0,
        pool_index: 0,
        get_disks: Arc::new(move || held.clone()),
        get_lockers: Arc::new(|| (Vec::new(), String::new())),
        get_endpoints: Arc::new(Vec::new),
        get_endpoint_strings: Arc::new(Vec::new),
        ns_mutex: new_ns_lock(false),
        deps: ObjectLayerDeps::standalone_with(sys_dirs),
    };
    (set, disks, directories)
}

/// Puts the metadata of a new upload as `q3` of the other volume.
async fn plant_in_other_volume(set: &ErasureObjects, disks: &[Arc<dyn StorageAPI>]) {
    let started = set.new_multipart_upload(BUCKET, OBJECT, ObjectOptions::default()).await.unwrap();
    let (_, parts_metadata) = set.check_upload_id_exists(BUCKET, OBJECT, &started.upload_id, false).await.unwrap();
    let ctx = Ctx::background();
    for (disk, meta) in disks.iter().zip(parts_metadata) {
        disk.write_metadata(&ctx, OTHER_VOLUME.into(), StoragePath::new(OTHER_VOLUME, "q3"), meta).await.unwrap();
    }
}

fn other_volume(directories: &Directories) -> Vec<Vec<PathBuf>> {
    directories.0.iter().map(|directory| tree(&directory.join(OTHER_VOLUME))).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_upload_id_stays_inside_the_upload_directory() {
    let (set, disks, directories) = set_on_directories().await;
    plant_in_other_volume(&set, &disks).await;
    let before = other_volume(&directories);

    // From `<sha>/<name>` below the multipart volume, three levels up is the drive itself.
    let accepted = accepted_by(&set, &id_of("../../../reports/q3")).await;

    assert!(accepted.is_empty(), "accepted: {accepted:?}");
    assert_eq!(other_volume(&directories), before, "another volume was changed");
}

/// A part of a freshly started upload, stored on a runtime with one thread.
async fn store_a_part() {
    let (set, _) = erasure_set();
    let started = set.new_multipart_upload(BUCKET, OBJECT, ObjectOptions::default()).await.unwrap();
    let part = PartRef { upload: UploadRef::new(BUCKET, OBJECT, &started.upload_id), part_id: 1 };
    set.put_object_part(part, &mut upload_body(b"photo"), ObjectOptions::default()).await.unwrap();
}

#[test]
fn a_part_of_a_real_upload_comes_back_on_a_current_thread_runtime() {
    let (done, finished) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(store_a_part());
        let _ = done.send(());
    });
    assert!(finished.recv_timeout(std::time::Duration::from_secs(20)).is_ok(), "the part upload did not come back");
}
