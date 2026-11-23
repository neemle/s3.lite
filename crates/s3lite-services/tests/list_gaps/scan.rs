//! The scan of the open uploads on the drives of a set (what ListMultipartUploads reads): drives that cannot answer, a scan that
//! is cancelled, and the identity of an upload (the bucket and the key it was opened for) that the copies on the drives do not
//! agree on or that does not fit its directory.
use crate::drive_set::DriveSet;
use anyhow::anyhow;
use crate::parts::{BUCKET, is_directory_of, open_upload, rewrite_uploads, upload_candidates};
use crate::prelude::Result;
use s3lite_config::internal::config::drive;
use s3lite_ctx::Ctx;
use s3lite_pools::{
    ErasureObjectsErasureMultipart4, MULTIPART_META_BUCKET, MULTIPART_META_OBJECT,
    scan_stored_multipart_uploads,
};
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_s3client::pkg::set;
use s3lite_service_core::cmd::BucketMetadataStore;
use s3lite_service_core::cmd::hub_ports::{NotificationRules, RemoteTargetAdministration};
use s3lite_types::cmd::{InsufficientReadQuorum, MultipartInfo, SlowDown};
use s3lite_types::cmd::storage_errors::StorageError;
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
use std::time::Duration;

async fn scan_as(set: &DriveSet, ctx: &Ctx, bucket: &str) -> Result<Vec<MultipartInfo>> {
    scan_stored_multipart_uploads(&set.set.deps.scanner.multipart_scan_slots, ctx, bucket, &[(0, 0, &*set.set)]).await
}

async fn scan(set: &DriveSet, bucket: &str) -> Result<Vec<MultipartInfo>> {
    scan_as(set, &Ctx::background(), bucket).await
}

fn objects_of(uploads: &[MultipartInfo]) -> Vec<String> {
    let mut objects: Vec<String> = uploads.iter().map(|upload| upload.object.clone()).collect();
    objects.sort();
    objects
}

async fn two_uploads(set: &DriveSet) -> (String, String) {
    (open_upload(set, "dir/first", ObjectOptions::default()).await, open_upload(set, "dir/second", ObjectOptions::default()).await)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_scan_lists_the_uploads_without_a_drive_and_needs_a_majority_of_the_drives() {
    let set = DriveSet::start("lg-scan-quorum").await;
    two_uploads(&set).await;
    set.drives[0].go_offline();
    let found = scan(&set, BUCKET).await.expect("three of four drives answer");
    assert_eq!(objects_of(&found), ["dir/first", "dir/second"]);

    set.drives[1].go_offline();
    let failure = scan(&set, BUCKET).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, InsufficientReadQuorum>(&failure).is_some(), "two of four drives do not intersect every read quorum: {failure}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_drive_that_asks_to_slow_down_stops_the_scan_and_so_does_a_cancelled_request() {
    let set = DriveSet::start("lg-scan-slow").await;
    two_uploads(&set).await;
    set.drives[2].fail_with("list_dir", || SlowDown {}.into());
    let slow = scan(&set, BUCKET).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, SlowDown>(&slow).is_some(), "{slow}");
    set.drives[2].clear();

    let cancelled = Ctx::background().with_timeout(Duration::from_secs(60));
    cancelled.cancel();
    let refused = scan_as(&set, &cancelled, BUCKET).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, SlowDown>(&refused).is_some(), "a scan of a request that is over does not start: {refused}");
    assert_eq!(scan(&set, BUCKET).await.expect("the slot of the cancelled scan was given back").len(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_scan_whose_request_ends_while_it_reads_the_uploads_gives_up() {
    let set = DriveSet::start("lg-scan-cancel").await;
    for index in 0..6 {
        open_upload(&set, &format!("dir/{index}"), ObjectOptions::default()).await;
    }
    let request = Ctx::background().with_timeout(Duration::from_secs(60));
    for drive in &set.drives {
        let ending = request.clone();
        drive.fail_with("read_version", move || {
            ending.cancel();
            anyhow::Error::new(StorageError::FileNotFound)
        });
    }
    let failure = scan_as(&set, &request, BUCKET).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, SlowDown>(&failure).is_some(), "{failure}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_upload_that_vanishes_while_the_scan_reads_it_is_left_out_and_a_failing_read_fails_the_scan() {
    let set = DriveSet::start("lg-scan-vanish").await;
    two_uploads(&set).await;
    for drive in &set.drives {
        drive.fail("read_version", || StorageError::FileNotFound);
    }
    let found = scan(&set, BUCKET).await.expect("an upload that is gone is not an error");
    assert!(found.is_empty(), "{found:?}");
    for drive in &set.drives {
        drive.clear();
        drive.fail("read_version", || StorageError::FaultyDisk);
    }
    assert!(scan(&set, BUCKET).await.is_err(), "the first failure of a read is the failure of the scan");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_upload_of_another_bucket_is_not_listed_even_when_the_drive_that_found_it_cannot_tell_whose_it_is() {
    let set = DriveSet::start("lg-scan-foreign").await;
    two_uploads(&set).await;
    open_upload_in(&set, "other", "dir/foreign").await;
    // the drive that lists the directories (the last one) cannot read the identity: all drives are asked for it
    set.drives[3].fail("read_version", || StorageError::FaultyDisk);
    let found = scan(&set, BUCKET).await.expect("one drive that cannot read the metadata is within the quorum");
    assert_eq!(objects_of(&found), ["dir/first", "dir/second"]);
    assert_eq!(objects_of(&scan(&set, "other").await.expect("scan")), ["dir/foreign"]);
}

async fn open_upload_in(set: &DriveSet, bucket: &str, object: &str) -> String {
    set.set.new_multipart_upload(bucket, object, ObjectOptions::default()).await.expect("new upload").upload_id
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_upload_that_carries_no_identity_on_any_drive_is_an_old_upload_and_is_not_listed() {
    let set = DriveSet::start("lg-scan-old").await;
    let (first, _second) = two_uploads(&set).await;
    rewrite_uploads(&set, &[0, 1, 2, 3], |candidate, file_info| {
        if is_directory_of(candidate, &first) {
            file_info.metadata.remove(MULTIPART_META_BUCKET);
            file_info.metadata.remove(MULTIPART_META_OBJECT);
        }
    })
    .await;
    let found = scan(&set, BUCKET).await.expect("an old upload is not an error");
    assert_eq!(objects_of(&found), ["dir/second"], "only the upload that records its bucket and key is listed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn copies_that_disagree_on_the_identity_of_an_upload_fail_the_scan_instead_of_hiding_the_upload() {
    let set = DriveSet::start("lg-scan-disagree").await;
    let (first, _second) = two_uploads(&set).await;
    rewrite_uploads(&set, &[0], |candidate, file_info| {
        if is_directory_of(candidate, &first) {
            file_info.metadata.remove(MULTIPART_META_BUCKET);
            file_info.metadata.remove(MULTIPART_META_OBJECT);
        }
    })
    .await;
    let failure = scan(&set, BUCKET).await.unwrap_err();
    assert!(failure.to_string().contains("inconsistent copies"), "one copy of an old format among copies of the new one: {failure}");

    rewrite_uploads(&set, &[0], |candidate, file_info| {
        if is_directory_of(candidate, &first) {
            file_info.metadata.insert(MULTIPART_META_BUCKET.to_string(), "other".to_string());
            file_info.metadata.insert(MULTIPART_META_OBJECT.to_string(), "dir/first".to_string());
        }
    })
    .await;
    let failure = scan(&set, BUCKET).await.unwrap_err();
    assert!(failure.to_string().contains("inconsistent copies"), "one copy of another bucket: {failure}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_identity_that_does_not_fit_the_directory_of_the_upload_fails_the_scan() {
    let set = DriveSet::start("lg-scan-misfit").await;
    let (first, _second) = two_uploads(&set).await;
    rewrite_uploads(&set, &[0, 1, 2, 3], |candidate, file_info| {
        if is_directory_of(candidate, &first) {
            file_info.metadata.insert(MULTIPART_META_OBJECT.to_string(), "dir/elsewhere".to_string());
        }
    })
    .await;
    let failure = scan(&set, BUCKET).await.unwrap_err();
    assert!(failure.to_string().contains("identity"), "the directory is named after another key: {failure}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_upload_directory_without_a_time_in_its_name_fails_the_scan_when_the_upload_records_its_identity() {
    let set = DriveSet::start("lg-scan-no-time").await;
    open_upload(&set, "dir/first", ObjectOptions::default()).await;
    for drive in 0..4 {
        for candidate in upload_candidates(&set, drive) {
            let upload_dir = set.system_directory(drive).join("multipart").join(&candidate);
            let plain = upload_dir.with_file_name(upload_dir.file_name().unwrap().to_string_lossy().split('x').next().unwrap().to_string());
            std::fs::rename(&upload_dir, &plain).unwrap();
        }
    }
    let failure = scan(&set, BUCKET).await.unwrap_err();
    assert!(failure.to_string().contains("identity"), "{failure}");
}
