//! ListMultipartUploads reads the open uploads from the drives. The cache of the uploads this process started
//! (`mpCache`) is empty after a restart, so a listing built on it lost every open upload. Here the uploads are made on a
//! drive by one object layer and listed by the scan of a layer that has seen none of them (the state after a restart).

use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_config::internal::config::drive;
use s3lite_pools::{
    ErasureObjects, ErasureObjectsErasureMultipart4, ObjectLayerDeps, UploadsPagination,
    scan_stored_multipart_uploads,
};
use s3lite_service_core::cmd::new_ns_lock;
use s3lite_service_core::cmd::hub_ports::LifecycleSysHandle;
use s3lite_sysio::disk;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::{Endpoint, ListMultipartsInfo, new_endpoint};
use s3lite_xl_storage::cmd::{new_xl_storage, new_xl_storage_disk_id_check};
use s3lite_xl_storage::cmd::OsMetrics;
use s3lite_xl_storage::host::{DefaultXlStorageHost, TraceBus, XlStorageHost};
use std::path::PathBuf;
use std::sync::Arc;

// The drive host: CI mode, so the temporary directory may sit on the root disk.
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

fn drive_host() -> Arc<dyn XlStorageHost> {
    Arc::new(DriveHost(DefaultXlStorageHost::new()))
}

fn ctx() -> Ctx {
    Ctx::background()
}

const DRIVES: usize = 4;

struct Fixture {
    dirs: Vec<PathBuf>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        for directory in &self.dirs {
            let _ = std::fs::remove_dir_all(directory);
        }
    }
}

fn endpoint(directory: &PathBuf, disk: i64) -> Endpoint {
    let mut ep = new_endpoint(directory.to_str().unwrap()).expect("local endpoint");
    ep.pool_idx = 0;
    ep.set_idx = 0;
    ep.disk_idx = disk;
    ep
}

// The fixtures pin the upstream system directory name of the volume layout they build.
fn legacy_deps() -> Arc<ObjectLayerDeps> {
    ObjectLayerDeps::standalone_with(SysDirs::new(".minio.sys").unwrap())
}

/// A temporary drive directory holding the `format.json` of drive `i` of the set.
fn formatted_drive_directory(tag: &str, nanos: u32, i: usize) -> PathBuf {
    let directory = std::env::temp_dir().join(format!("s3lite-mpl-{}-{}-{}-{}", tag, std::process::id(), nanos, i));
    let ids: Vec<String> = (0..DRIVES).map(|drive| format!("\"disk-{drive}\"")).collect();
    let format = format!(
        "{{\"version\":\"1\",\"format\":\"xl\",\"id\":\"deployment-1\",\"xl\":{{\"version\":\"3\",\"this\":\"disk-{i}\",\"sets\":[[{}]],\"distributionAlgo\":\"SIPMOD+PARITY\"}}}}",
        ids.join(",")
    );
    std::fs::create_dir_all(directory.join(".minio.sys")).unwrap();
    std::fs::write(directory.join(".minio.sys").join("format.json"), format).unwrap();
    directory
}

// A set of four formatted drives (parity 2) on temporary directories; both buckets exist.
async fn four_drive_set(tag: &str) -> (Fixture, Arc<ErasureObjects>) {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
    let _ = ctx();
    let (mut dirs, mut drives): (Vec<PathBuf>, Vec<Option<Arc<dyn s3lite_ports::ports::storage::StorageAPI>>>) = (Vec::new(), Vec::new());
    for i in 0..DRIVES {
        let directory = formatted_drive_directory(tag, nanos, i);
        let disk = new_xl_storage_disk_id_check(new_xl_storage(endpoint(&directory, i as i64), false, drive_host(), SysDirs::new(".minio.sys").unwrap()).expect("newXLStorage"), false);
        disk.set_disk_id(&format!("disk-{i}")); // a drive is online once its ID is known
        for volume in ["bkt", "other", ".minio.sys/multipart"] {
            let _ = disk.make_vol(&ctx(), volume.to_string()).await; // the meta volume may exist already
        }
        dirs.push(directory);
        drives.push(Some(disk));
    }
    let er = ErasureObjects {
        set_drive_count: DRIVES,
        default_parity_count: 2,
        set_index: 0,
        pool_index: 0,
        get_disks: Arc::new(move || drives.clone()),
        get_lockers: Arc::new(|| (Vec::new(), String::new())),
        get_endpoints: Arc::new(Vec::new),
        get_endpoint_strings: Arc::new(Vec::new),
        ns_mutex: new_ns_lock(false),
        deps: legacy_deps(),
    };
    (Fixture { dirs }, Arc::new(er))
}

async fn start(erasure_objects: &ErasureObjects, bucket: &str, object: &str) -> String {
    erasure_objects.perform_new_multipart_upload(bucket, object, ObjectOptions::default()).await.expect("newMultipartUpload").upload_id
}

// What a listing returns after a restart: the drives are scanned, nothing is remembered.
async fn listed(erasure_objects: &ErasureObjects, bucket: &str, prefix: &str, delimiter: &str, max: i32) -> ListMultipartsInfo {
    let stored = scan_stored_multipart_uploads(&erasure_objects.deps.scanner.multipart_scan_slots, &ctx(), bucket, &[(0, 0, erasure_objects)]).await.expect("scan");
    UploadsPagination { prefix, key_marker: "", upload_id_marker: "", delimiter, max_uploads: max }.paginate(stored)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn open_uploads_are_listed_from_the_drives_of_a_layer_that_started_none_of_them() {
    let (_fx, er) = four_drive_set("all").await;
    let (started, second_started) = (start(&er, "bkt", "dir/open-upload").await, start(&er, "bkt", "dir/second").await);
    let foreign = start(&er, "other", "dir/open-upload").await;

    let all = listed(&er, "bkt", "", "", 1000).await;
    let mut ids: Vec<&str> = all.uploads.iter().map(|upload| upload.upload_id.as_str()).collect();
    ids.sort();
    let mut want = vec![started.as_str(), second_started.as_str()];
    want.sort();
    assert_eq!(ids, want, "both uploads of the bucket, none of the other bucket ({foreign})");
    assert!(all.uploads.iter().all(|upload| upload.bucket == "bkt" && !upload.initiated.is_zero()));
    assert!(!all.is_truncated);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_prefix_selects_the_keys_that_start_with_it_not_only_the_key_that_equals_it() {
    let (_fx, er) = four_drive_set("prefix").await;
    let started = start(&er, "bkt", "dir/open-upload").await;
    start(&er, "bkt", "other-dir/x").await;

    let by_partial = listed(&er, "bkt", "dir/open", "", 1000).await;
    assert_eq!(by_partial.uploads.iter().map(|upload| upload.upload_id.clone()).collect::<Vec<_>>(), vec![started.clone()]);
    let by_dir = listed(&er, "bkt", "dir/", "", 1000).await;
    assert_eq!(by_dir.uploads.len(), 1);
    assert_eq!(by_dir.uploads[0].object, "dir/open-upload");
    assert!(listed(&er, "bkt", "nothing", "", 1000).await.uploads.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_delimiter_and_the_page_size_apply_to_the_listing_from_the_drives() {
    let (_fx, er) = four_drive_set("page").await;
    start(&er, "bkt", "dir/one").await;
    start(&er, "bkt", "dir/two").await;
    start(&er, "bkt", "top").await;

    let grouped = listed(&er, "bkt", "", "/", 1000).await;
    assert_eq!(grouped.common_prefixes, vec!["dir/".to_string()]);
    assert_eq!(grouped.uploads.iter().map(|upload| upload.object.as_str()).collect::<Vec<_>>(), vec!["top"]);

    let page = listed(&er, "bkt", "", "", 2).await;
    assert_eq!(page.uploads.len(), 2);
    assert!(page.is_truncated);
    assert_eq!(page.next_key_marker, "dir/two");
}
