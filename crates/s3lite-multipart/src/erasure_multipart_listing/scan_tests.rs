//! The scan of the open uploads in its preflight form (the one that diagnoses the uploads without an identity instead of
//! listing uploads) and the reads of single candidates: what the report of the set counts, which copies stop the diagnosis and
//! how a candidate that is not named like an upload directory is refused.
use super::super::*;
use super::*;
use crate::domain::kernel::sysdirs::SysDirs;
use s3lite_service_core::prelude::Result;
use std::sync::Arc;
use base64::Engine as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_ctx::Ctx;
use s3lite_types::cmd::{Endpoint, new_endpoint};
use s3lite_types::reloc::xl_consts::ReadOptions;
use s3lite_xl_storage::cmd::{OsMetrics, new_xl_storage, new_xl_storage_disk_id_check};
use s3lite_xl_storage::host::{DefaultXlStorageHost, TraceBus, XlStorageHost};
use std::path::PathBuf;

const DRIVES: usize = 4;
const BUCKET: &str = "bkt";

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

struct Bed {
    set: ErasureObjects,
    drives: Vec<Arc<dyn StorageAPI>>,
    directories: Vec<PathBuf>,
}

impl Drop for Bed {
    fn drop(&mut self) {
        for directory in &self.directories {
            let _ = std::fs::remove_dir_all(directory);
        }
    }
}

fn endpoint(directory: &std::path::Path, disk: i64) -> Endpoint {
    let mut endpoint = new_endpoint(directory.to_str().unwrap()).expect("local endpoint");
    endpoint.pool_idx = 0;
    endpoint.set_idx = 0;
    endpoint.disk_idx = disk;
    endpoint
}

/// The format file of the drive `index` of a set of `DRIVES`.
fn format_of(index: usize) -> String {
    let ids: Vec<String> = (0..DRIVES).map(|drive| format!("\"disk-{drive}\"")).collect();
    format!(
        "{{\"version\":\"1\",\"format\":\"xl\",\"id\":\"deployment-1\",\"xl\":{{\"version\":\"3\",\"this\":\"disk-{index}\",\"sets\":[[{}]],\"distributionAlgo\":\"SIPMOD+PARITY\"}}}}",
        ids.join(",")
    )
}

/// One formatted drive on the directory, with the bucket and the multipart volume made.
async fn formatted_drive(directory: &std::path::Path, index: usize, sys_dirs: &SysDirs) -> Arc<dyn StorageAPI> {
    std::fs::create_dir_all(directory.join(".minio.sys")).unwrap();
    std::fs::write(directory.join(".minio.sys").join("format.json"), format_of(index)).unwrap();
    let host: Arc<dyn XlStorageHost> = Arc::new(DriveHost(DefaultXlStorageHost::new()));
    let disk = new_xl_storage_disk_id_check(new_xl_storage(endpoint(directory, index as i64), false, host, sys_dirs.clone()).expect("a drive"), false);
    disk.set_disk_id(&format!("disk-{index}"));
    for volume in [BUCKET, ".minio.sys/multipart"] {
        let _ = disk.make_vol(&Ctx::background(), volume.to_string()).await; // the system volumes may exist already
    }
    disk
}

/// A set of four formatted drives (parity 2) on temporary directories; the bucket exists.
async fn bed(tag: &str) -> Bed {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
    let sys_dirs = SysDirs::new(".minio.sys").unwrap();
    let (mut directories, mut drives): (Vec<PathBuf>, Vec<Arc<dyn StorageAPI>>) = (Vec::new(), Vec::new());
    for index in 0..DRIVES {
        let directory = std::env::temp_dir().join(format!("s3lite-scan-{tag}-{}-{nanos}-{index}", std::process::id()));
        drives.push(formatted_drive(&directory, index, &sys_dirs).await);
        directories.push(directory);
    }
    let listed: Vec<Option<Arc<dyn StorageAPI>>> = drives.iter().cloned().map(Some).collect();
    let set = ErasureObjects {
        set_drive_count: DRIVES,
        default_parity_count: 2,
        set_index: 0,
        pool_index: 0,
        get_disks: Arc::new(move || listed.clone()),
        get_lockers: Arc::new(|| (Vec::new(), String::new())),
        get_endpoints: Arc::new(Vec::new),
        get_endpoint_strings: Arc::new(Vec::new),
        ns_mutex: new_ns_lock(false),
        deps: ObjectLayerDeps::standalone_with(sys_dirs),
    };
    Bed { set, drives, directories }
}

static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(8);

impl Bed {
    async fn open(&self, object: &str) -> String {
        self.set.perform_new_multipart_upload(BUCKET, object, ObjectOptions::default()).await.expect("new upload").upload_id
    }

    /// The directories of the open uploads on a drive.
    fn candidates(&self, drive: usize) -> Vec<String> {
        let multipart = self.directories[drive].join(".minio.sys").join("multipart");
        let mut found = Vec::new();
        for sha_dir in std::fs::read_dir(&multipart).into_iter().flatten().flatten() {
            for upload_dir in std::fs::read_dir(sha_dir.path()).into_iter().flatten().flatten() {
                found.push(format!("{}/{}", sha_dir.file_name().to_string_lossy(), upload_dir.file_name().to_string_lossy()));
            }
        }
        found.sort();
        found
    }

    /// Rewrites the metadata of the uploads on the drives, told the directory of the upload.
    async fn rewrite(&self, drives: &[usize], change: impl Fn(&str, &mut FileInfo)) {
        for &drive in drives {
            for candidate in self.candidates(drive) {
                let path = StoragePath::new(".minio.sys/multipart".to_string(), candidate.clone());
                let location = VersionLoc { origvolume: String::new(), path: path.clone(), version_id: String::new() };
                let mut file_info = self.drives[drive].read_version(&Ctx::background(), location, ReadOptions::default()).await.expect("metadata");
                change(&candidate, &mut file_info);
                self.drives[drive].write_metadata(&Ctx::background(), String::new(), path, file_info).await.expect("rewritten");
            }
        }
    }

    /// The report of the scan of the set, and what it returned.
    async fn scan(&self, bucket: &str, preflight: bool) -> (Result<Vec<MultipartInfo>>, MultipartScanSet) {
        let scan = start_multipart_scan(&SLOTS, &Ctx::background(), preflight).await.expect("a slot of the scan");
        let outcome = self.set.scan_multipart_uploads(&scan, bucket, 0, 0).await;
        let report = scan.sets.lock().pop().expect("the report of the set");
        scan.close();
        (outcome, report)
    }
}

fn is_directory_of(candidate: &str, upload_id: &str) -> bool {
    use base64::Engine as _;
    let decoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(upload_id).expect("an upload ID");
    let text = String::from_utf8(decoded).expect("text");
    let (_, upload_uuid) = text.split_once('.').expect("deployment and upload");
    candidate.ends_with(&format!("/{upload_uuid}"))
}

fn strip_identity(file_info: &mut FileInfo) {
    file_info.metadata.remove(MULTIPART_META_BUCKET);
    file_info.metadata.remove(MULTIPART_META_OBJECT);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_preflight_scan_counts_the_uploads_without_identity_and_keeps_the_oldest_of_them() {
    let bed = bed("preflight-count").await;
    let (first, second, third) = (bed.open("dir/first").await, bed.open("dir/second").await, bed.open("dir/third").await);
    bed.rewrite(&[0, 1, 2, 3], |candidate, file_info| {
        if is_directory_of(candidate, &second) || is_directory_of(candidate, &third) {
            strip_identity(file_info);
        }
    })
    .await;

    let (outcome, report) = bed.scan(BUCKET, true).await;

    assert!(outcome.expect("the diagnosis").is_empty(), "a preflight scan lists no uploads");
    assert_eq!((report.candidates, report.scanned_drives, report.legacy_uploads), (3, DRIVES as i64, 2), "{first}");
    assert!(!report.oldest_legacy.is_zero(), "the oldest of the uploads without identity is remembered");
    assert!(report.error.is_empty() && report.uncovered_drives.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_preflight_scan_goes_on_past_a_copy_that_is_missing_and_stops_at_one_that_cannot_be_read() {
    let bed = bed("preflight-copies").await;
    let upload_id = bed.open("dir/first").await;
    bed.rewrite(&[0, 1, 2, 3], |_, file_info| strip_identity(file_info)).await;
    // one drive lost the upload altogether: that copy is simply not there
    for candidate in bed.candidates(0) {
        std::fs::remove_dir_all(bed.directories[0].join(".minio.sys").join("multipart").join(&candidate)).unwrap();
    }
    let (outcome, report) = bed.scan(BUCKET, true).await;
    outcome.expect("a copy that is not found does not stop the diagnosis");
    assert_eq!(report.legacy_uploads, 1, "{upload_id}");

    // another one holds a metadata file that cannot be read
    for candidate in bed.candidates(1) {
        std::fs::write(bed.directories[1].join(".minio.sys").join("multipart").join(&candidate).join("xl.meta"), b"not a metadata file").unwrap();
    }
    let (outcome, report) = bed.scan(BUCKET, true).await;
    assert!(outcome.is_err(), "an unreadable copy prevents a complete diagnosis");
    assert!(!report.error.is_empty(), "the report of the set holds the failure");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_preflight_scan_refuses_an_upload_that_records_an_identity_its_directory_does_not_fit() {
    let bed = bed("preflight-misfit").await;
    bed.open("dir/first").await;
    bed.rewrite(&[0, 1, 2, 3], |_, file_info| {
        file_info.metadata.insert(MULTIPART_META_OBJECT.to_string(), "dir/elsewhere".to_string());
    })
    .await;
    let (outcome, report) = bed.scan(BUCKET, true).await;
    let failure = outcome.unwrap_err();
    assert!(failure.to_string().contains("identity"), "{failure:#}");
    assert!(report.error.contains("identity"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_scan_of_all_buckets_lists_the_uploads_of_every_bucket() {
    let bed = bed("all-buckets").await;
    bed.open("dir/first").await;
    for disk in &bed.drives {
        disk.make_vol(&Ctx::background(), "other".to_string()).await.expect("bucket");
    }
    bed.set.perform_new_multipart_upload("other", "dir/second", ObjectOptions::default()).await.expect("new upload");
    let (outcome, _) = bed.scan("", false).await;
    let mut buckets: Vec<String> = outcome.expect("scan").into_iter().map(|upload| upload.bucket).collect();
    buckets.sort();
    assert_eq!(buckets, ["bkt", "other"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_candidate_that_is_not_named_like_an_upload_directory_is_refused_and_a_scan_that_is_over_reads_nothing() {
    let bed = bed("candidates").await;
    let scan = start_multipart_scan(&SLOTS, &Ctx::background(), false).await.expect("a slot of the scan");
    for candidate in ["no-slash", "/upload", "hash/", "hash/upload/deeper"] {
        let refused = bed.set.read_multipart_upload_candidate(&scan, BUCKET, candidate, None).await.unwrap_err();
        assert!(s3lite_errkit::has(&refused, &MultipartListingError::MultipartListingIdentity), "{candidate}: {refused:#}");
    }
    scan.close();
    let over = bed.set.read_multipart_upload_candidate(&scan, BUCKET, "hash/upload", None).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, SlowDown>(&over).is_some(), "{over:#}");
}
