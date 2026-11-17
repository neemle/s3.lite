//! ListMultipartUploads reads the open uploads from the drives. The cache of the uploads this process started
//! (`mpCache`) is empty after a restart, so a listing built on it lost every open upload. Here the uploads are made on a
//! drive by one object layer and listed by the scan of a layer that has seen none of them (the state after a restart).
#![allow(non_snake_case)]
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_services::cmd::*;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::cmd::{Endpoint, ListMultipartsInfo, NewEndpoint};
use s3lite_xl_storage::cmd::{newXLStorage, newXLStorageDiskIDCheck};
use s3lite_xl_storage::cmd::osMetrics;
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
    fn os_metrics(&self) -> &osMetrics {
        self.0.os_metrics()
    }
}

fn drive_host() -> Arc<dyn XlStorageHost> {
    Arc::new(DriveHost(DefaultXlStorageHost::new()))
}

fn ctx() -> Ctx {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        s3lite_types::cmd::registerErrorCloners();
    });
    Ctx::background()
}

const DRIVES: usize = 4;

struct Fixture {
    dirs: Vec<PathBuf>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        for dir in &self.dirs {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

fn endpoint(dir: &PathBuf, disk: i64) -> Endpoint {
    let mut ep = NewEndpoint(dir.to_str().unwrap()).expect("local endpoint");
    ep.PoolIdx = 0;
    ep.SetIdx = 0;
    ep.DiskIdx = disk;
    ep
}

// The fixtures pin the upstream system directory name of the volume layout they build.
fn legacy_deps() -> Arc<ObjectLayerDeps> {
    ObjectLayerDeps::standalone_with(SysDirs::new(".minio.sys").unwrap())
}

// A set of four formatted drives (parity 2) on temporary directories; both buckets exist.
async fn four_drive_set(tag: &str) -> (Fixture, Arc<erasureObjects>) {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
    let _ = ctx();
    let (mut dirs, mut drives): (Vec<PathBuf>, Vec<Option<Arc<dyn s3lite_ports::ports::storage::StorageAPI>>>) = (Vec::new(), Vec::new());
    for i in 0..DRIVES {
        let dir = std::env::temp_dir().join(format!("s3lite-mpl-{}-{}-{}-{}", tag, std::process::id(), nanos, i));
        let ids: Vec<String> = (0..DRIVES).map(|d| format!("\"disk-{d}\"")).collect();
        let format = format!(
            "{{\"version\":\"1\",\"format\":\"xl\",\"id\":\"deployment-1\",\"xl\":{{\"version\":\"3\",\"this\":\"disk-{i}\",\"sets\":[[{}]],\"distributionAlgo\":\"SIPMOD+PARITY\"}}}}",
            ids.join(",")
        );
        std::fs::create_dir_all(dir.join(".minio.sys")).unwrap();
        std::fs::write(dir.join(".minio.sys").join("format.json"), format).unwrap();
        let disk = newXLStorageDiskIDCheck(newXLStorage(endpoint(&dir, i as i64), false, drive_host(), SysDirs::new(".minio.sys").unwrap()).expect("newXLStorage"), false);
        disk.SetDiskID(&format!("disk-{i}")); // a drive is online once its ID is known
        for volume in ["bkt", "other", ".minio.sys/multipart"] {
            let _ = disk.MakeVol(&ctx(), volume).await; // the meta volume may exist already
        }
        dirs.push(dir);
        drives.push(Some(disk));
    }
    let er = erasureObjects {
        setDriveCount: DRIVES,
        defaultParityCount: 2,
        setIndex: 0,
        poolIndex: 0,
        getDisks: Arc::new(move || drives.clone()),
        getLockers: Arc::new(|| (Vec::new(), String::new())),
        getEndpoints: Arc::new(Vec::new),
        getEndpointStrings: Arc::new(Vec::new),
        nsMutex: newNSLock(false),
        deps: legacy_deps(),
    };
    (Fixture { dirs }, Arc::new(er))
}

async fn start(er: &erasureObjects, bucket: &str, object: &str) -> String {
    er.newMultipartUpload(bucket, object, ObjectOptions::default()).await.expect("newMultipartUpload").UploadID
}

// What a listing returns after a restart: the drives are scanned, nothing is remembered.
async fn listed(er: &erasureObjects, bucket: &str, prefix: &str, delimiter: &str, max: i32) -> ListMultipartsInfo {
    let stored = scanStoredMultipartUploads(&er.deps.scanner.multipart_scan_slots, &ctx(), bucket, &[(0, 0, er)]).await.expect("scan");
    paginateMultipartUploads(stored, prefix, "", "", delimiter, max)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn open_uploads_are_listed_from_the_drives_of_a_layer_that_started_none_of_them() {
    let (_fx, er) = four_drive_set("all").await;
    let (a, b) = (start(&er, "bkt", "dir/open-upload").await, start(&er, "bkt", "dir/second").await);
    let foreign = start(&er, "other", "dir/open-upload").await;

    let all = listed(&er, "bkt", "", "", 1000).await;
    let mut ids: Vec<&str> = all.Uploads.iter().map(|u| u.UploadID.as_str()).collect();
    ids.sort();
    let mut want = vec![a.as_str(), b.as_str()];
    want.sort();
    assert_eq!(ids, want, "both uploads of the bucket, none of the other bucket ({foreign})");
    assert!(all.Uploads.iter().all(|u| u.Bucket == "bkt" && !u.Initiated.is_zero()));
    assert!(!all.IsTruncated);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_prefix_selects_the_keys_that_start_with_it_not_only_the_key_that_equals_it() {
    let (_fx, er) = four_drive_set("prefix").await;
    let a = start(&er, "bkt", "dir/open-upload").await;
    start(&er, "bkt", "other-dir/x").await;

    let by_partial = listed(&er, "bkt", "dir/open", "", 1000).await;
    assert_eq!(by_partial.Uploads.iter().map(|u| u.UploadID.clone()).collect::<Vec<_>>(), vec![a.clone()]);
    let by_dir = listed(&er, "bkt", "dir/", "", 1000).await;
    assert_eq!(by_dir.Uploads.len(), 1);
    assert_eq!(by_dir.Uploads[0].Object, "dir/open-upload");
    assert!(listed(&er, "bkt", "nothing", "", 1000).await.Uploads.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_delimiter_and_the_page_size_apply_to_the_listing_from_the_drives() {
    let (_fx, er) = four_drive_set("page").await;
    start(&er, "bkt", "dir/one").await;
    start(&er, "bkt", "dir/two").await;
    start(&er, "bkt", "top").await;

    let grouped = listed(&er, "bkt", "", "/", 1000).await;
    assert_eq!(grouped.CommonPrefixes, vec!["dir/".to_string()]);
    assert_eq!(grouped.Uploads.iter().map(|u| u.Object.as_str()).collect::<Vec<_>>(), vec!["top"]);

    let page = listed(&er, "bkt", "", "", 2).await;
    assert_eq!(page.Uploads.len(), 2);
    assert!(page.IsTruncated);
    assert_eq!(page.NextKeyMarker, "dir/two");
}
