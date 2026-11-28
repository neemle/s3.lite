use super::{
    ErasureObjectsErasureMultipartListing1, ErasureObjectsErasureMultipartListing2,
    MULTIPART_SCAN_ENTRY_LIMIT, MultipartScanSet, ScanProgress,
    multipart_legacy_identity, scan_stored_multipart_uploads, start_multipart_scan,
};
use crate::erasure_multipart::UploadsPagination;
use crate::{
    ErasureObjects, FileInfo, InsufficientReadQuorum, MULTIPART_METADATA_SCAN_CONCURRENCY,
    MULTIPART_META_BUCKET, MULTIPART_META_OBJECT, MultipartInfo, MultipartListingError,
    ObjectLayerDeps, SlowDown, StorageError, new_ns_lock,
};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::Arc;
use std::sync::atomic::Ordering;

static ONE_SCAN_SLOT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
static EMPTY_SCAN_SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(0);

#[tokio::test]
async fn multipart_scan_admission_tracks_slots_and_prioritizes_cancellation() {
    let scan = start_multipart_scan(&ONE_SCAN_SLOT, &Ctx::background(), true).await.unwrap();
    assert!(scan.preflight);
    assert_eq!(scan.remaining.load(Ordering::SeqCst), MULTIPART_SCAN_ENTRY_LIMIT);
    assert_eq!(ONE_SCAN_SLOT.available_permits(), 0);

    let refused = match start_multipart_scan(&ONE_SCAN_SLOT, &Ctx::background(), false).await {
        Err(error) => error,
        Ok(_) => panic!("a second scan cannot acquire the occupied slot"),
    };
    assert!(s3lite_errkit::find::<_, SlowDown>(&refused).is_some());

    scan.close();
    assert_eq!(ONE_SCAN_SLOT.available_permits(), 1);
    assert!(scan.ctx.err().is_some(), "closing a scan cancels its worker context");

    let ctx = Ctx::background();
    ctx.cancel();
    let canceled = match start_multipart_scan(&EMPTY_SCAN_SLOTS, &ctx, false).await {
        Err(error) => error,
        Ok(_) => panic!("a canceled request cannot begin a scan"),
    };
    assert!(s3lite_ctx::is_canceled(&canceled));
}

#[test]
fn drive_error_report_keeps_uncovered_indices_and_the_last_throttle() {
    let mut report = MultipartScanSet { drives: 6, ..Default::default() };
    let error = ErasureObjects::record_drive_errors(
        &mut report,
        vec![
            None,
            Some(anyhow::Error::new(SlowDown {}).context("drive one")),
            Some(StorageError::DiskNotFound.into()),
            None,
            Some(anyhow::Error::new(SlowDown {}).context("drive four")),
            Some(StorageError::FileNotFound.into()),
        ],
    )
    .expect("a drive throttled the scan");

    assert_eq!(report.scanned_drives, 2);
    assert_eq!(report.uncovered_drives, [1, 2, 4, 5]);
    assert_eq!(error.to_string(), "drive four");
    assert!(s3lite_errkit::find::<_, SlowDown>(&error).is_some());
}

fn set_with_missing_drives() -> ErasureObjects {
    ErasureObjects {
        set_drive_count: 4,
        default_parity_count: 2,
        set_index: 0,
        pool_index: 0,
        get_disks: Arc::new(|| vec![None; 4]),
        get_lockers: Arc::new(|| (Vec::new(), String::new())),
        get_endpoints: Arc::new(Vec::new),
        get_endpoint_strings: Arc::new(Vec::new),
        ns_mutex: new_ns_lock(false),
        deps: ObjectLayerDeps::standalone(),
    }
}

#[tokio::test]
async fn stored_upload_scan_releases_the_slot_on_success_and_quorum_failure() {
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let ctx = Ctx::background();

    let empty = scan_stored_multipart_uploads(&SLOTS, &ctx, "photos", &[]).await.unwrap();
    assert!(empty.is_empty());
    assert_eq!(SLOTS.available_permits(), 1);

    let missing = set_with_missing_drives();
    let mut trailing = missing.clone();
    trailing.get_disks = Arc::new(|| panic!("the scan should stop when a set loses quorum"));
    let failed = scan_stored_multipart_uploads(&SLOTS, &ctx, "photos", &[(2, 3, &missing), (2, 4, &trailing)])
        .await
        .unwrap_err();
    let quorum = s3lite_errkit::find::<_, InsufficientReadQuorum>(&failed).expect("read quorum failure");
    assert_eq!(quorum.bucket, "photos");
    assert_eq!(SLOTS.available_permits(), 1);

    let occupied = SLOTS.try_acquire().unwrap();
    let refused = scan_stored_multipart_uploads(&SLOTS, &ctx, "photos", &[]).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, SlowDown>(&refused).is_some());
    ctx.cancel();
    let canceled = scan_stored_multipart_uploads(&SLOTS, &ctx, "photos", &[]).await.unwrap_err();
    assert!(s3lite_ctx::is_canceled(&canceled));
    assert_eq!(SLOTS.available_permits(), 0);
    drop(occupied);
    assert_eq!(SLOTS.available_permits(), 1);
}

#[tokio::test]
async fn candidate_read_stops_on_malformed_paths_and_cancellation_while_waiting() {
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let mut set = set_with_missing_drives();
    set.get_disks = Arc::new(|| panic!("neither case should read drive metadata"));
    let ctx = Ctx::background();
    let scan = start_multipart_scan(&SLOTS, &ctx, false).await.unwrap();

    for path in ["no-separator", "/upload", "hash/", "hash/upload/extra"] {
        let refused = set.read_multipart_upload_candidate(&scan, "photos", path, None).await.unwrap_err();
        assert!(s3lite_errkit::has(&refused, &MultipartListingError::MultipartListingIdentity), "{path}");
    }

    let metadata_permits = scan.metadata_slots.try_acquire_many(MULTIPART_METADATA_SCAN_CONCURRENCY as u32).unwrap();
    let waiting = set.read_multipart_upload_candidate(&scan, "photos", "hash/upload", None);
    tokio::pin!(waiting);
    assert!(futures::poll!(waiting.as_mut()).is_pending());
    scan.close();
    let refused = waiting.await.unwrap_err();
    assert!(s3lite_errkit::find::<_, SlowDown>(&refused).is_some());
    let refused = set.read_multipart_upload_candidate(&scan, "photos", "hash/upload", None).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, SlowDown>(&refused).is_some());
    drop(metadata_permits);
    assert_eq!(SLOTS.available_permits(), 1);
}

#[test]
fn scan_identity_must_match_the_bucket_object_and_the_directory_hash() {
    let set = set_with_missing_drives();
    let sha_dir = "6bee812e289e96041a3110c60c70f1b1cebd4834c6ec94e038800a81916844a8";
    let mut info = FileInfo::default();

    for (bucket, object, directory, valid) in [
        ("photos", "album/first.jpg", sha_dir, true),
        ("photos", "album/first.jpg", "different-hash", false),
        ("", "album/first.jpg", sha_dir, false),
        ("photos", "", sha_dir, false),
        ("UPPERCASE", "album/first.jpg", sha_dir, false),
        ("photos", "album//first.jpg", sha_dir, false),
    ] {
        info.metadata.insert(MULTIPART_META_BUCKET.to_string(), bucket.to_string());
        info.metadata.insert(MULTIPART_META_OBJECT.to_string(), object.to_string());
        assert_eq!(set.multipart_identity(&info, directory), (bucket.to_string(), object.to_string(), valid));
    }
}

#[test]
fn legacy_identity_requires_both_bucket_and_object_metadata_to_be_absent() {
    assert!(multipart_legacy_identity(&FileInfo::default()));

    let mut bucket_only = FileInfo::default();
    bucket_only.metadata.insert(MULTIPART_META_BUCKET.to_string(), "bucket".to_string());
    assert!(!multipart_legacy_identity(&bucket_only));

    let mut object_only = FileInfo::default();
    object_only.metadata.insert(MULTIPART_META_OBJECT.to_string(), "object".to_string());
    assert!(!multipart_legacy_identity(&object_only));

    let mut empty_fields = FileInfo::default();
    empty_fields.metadata.insert(MULTIPART_META_BUCKET.to_string(), String::new());
    empty_fields.metadata.insert(MULTIPART_META_OBJECT.to_string(), String::new());
    assert!(!multipart_legacy_identity(&empty_fields));
}

#[test]
fn scan_progress_ignores_vanished_copies_keeps_first_error_and_tracks_found_uploads() {
    let mut progress = ScanProgress { error: None, report: MultipartScanSet::default(), uploads: Vec::new() };
    progress.record(Err(anyhow::Error::new(StorageError::FileNotFound)), false);
    progress.record(Err(anyhow::Error::new(StorageError::FileVersionNotFound)), false);
    assert!(progress.error.is_none());

    progress.record(Err(anyhow::anyhow!("first read failure")), false);
    progress.record(Err(anyhow::anyhow!("later read failure")), false);
    assert_eq!(progress.error.as_ref().unwrap().to_string(), "first read failure");

    let early = Timestamp::from_unix(10, 0).unwrap();
    let earlier = Timestamp::from_unix(5, 0).unwrap();
    progress.record(Ok((MultipartInfo { initiated: early, ..Default::default() }, false, true)), true);
    progress.record(Ok((MultipartInfo { initiated: earlier, ..Default::default() }, false, true)), true);
    progress.record(Ok((MultipartInfo { initiated: early, ..Default::default() }, false, true)), true);
    assert_eq!(progress.report.legacy_uploads, 3);
    assert_eq!(progress.report.oldest_legacy, earlier);

    progress.record(Ok((MultipartInfo { upload_id: "found".to_string(), ..Default::default() }, true, false)), false);
    progress.record(Ok((MultipartInfo { upload_id: "preflight".to_string(), ..Default::default() }, true, false)), true);
    progress.record(Ok((MultipartInfo { upload_id: "not found".to_string(), ..Default::default() }, false, false)), false);
    assert_eq!(progress.uploads.len(), 1);
    assert_eq!(progress.uploads[0].upload_id, "found");
}

#[path = "upload_pagination_tests.rs"]
mod upload_pagination;
