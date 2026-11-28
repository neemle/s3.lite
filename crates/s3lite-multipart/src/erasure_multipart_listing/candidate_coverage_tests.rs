use super::*;
use crate::erasure_multipart::memory_drive_tests::DriveFault;
use crate::erasure_multipart::upload_lifecycle_tests::{BUCKET, OBJECT, erasure_set};
use super::super::*;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::Arc;

async fn candidate_path(set: &ErasureObjects) -> String {
    let started = set.new_multipart_upload(BUCKET, OBJECT, ObjectOptions::default()).await.unwrap();
    set.get_upload_id_dir(BUCKET, OBJECT, &started.upload_id)
}

#[tokio::test]
async fn certification_falls_back_to_quorum_when_its_source_copy_vanished() {
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let (set, drives) = erasure_set();
    let path = candidate_path(&set).await;
    drives[0].set_fault(Some(DriveFault::ReadMetadata(StorageError::FileNotFound)));
    let ctx = Ctx::background();
    let scan = start_multipart_scan(&SLOTS, &ctx, false).await.unwrap();
    let (upload, found, legacy) =
        set.read_multipart_upload_candidate(&scan, BUCKET, &path, Some(&*drives[0])).await.unwrap();
    assert!(found && !legacy);
    assert_eq!((upload.bucket.as_str(), upload.object.as_str()), (BUCKET, OBJECT));
    let (_, other_bucket, legacy) = set.read_multipart_upload_candidate(&scan, "backup", &path, None).await.unwrap();
    assert!(!other_bucket && !legacy);
    scan.close();
}

#[tokio::test]
async fn preflight_tolerates_missing_copies_but_reports_an_unreadable_drive() {
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let (set, drives) = erasure_set();
    let native = candidate_path(&set).await;
    drives[0].set_fault(Some(DriveFault::ReadMetadata(StorageError::FileNotFound)));
    drives[1].set_fault(Some(DriveFault::ReadMetadata(StorageError::FileVersionNotFound)));
    let scan = start_multipart_scan(&SLOTS, &Ctx::background(), true).await.unwrap();
    let (_, found, legacy) = set.read_multipart_upload_candidate(&scan, BUCKET, &native, None).await.unwrap();
    assert!(found && !legacy);

    drives[1].set_fault(Some(DriveFault::ReadMetadata(StorageError::FileAccessDenied)));
    let error = set.read_multipart_upload_candidate(&scan, BUCKET, &native, None).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FileAccessDenied));
    scan.close();
}

#[tokio::test]
async fn an_identity_bearing_upload_without_a_native_timestamp_is_reported_as_damaged() {
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let ctx = Ctx::background();
    let (set, drives) = erasure_set();
    let native = candidate_path(&set).await;
    let unversioned_id = "355d26af-2aea-41ce-90df-e0ae78ed82a6";
    let path = set.get_upload_id_dir(BUCKET, OBJECT, unversioned_id);
    for drive in &drives {
        let metadata = drive.metadata(set.sys().multipart(), &native).unwrap();
        let location = StoragePath::new(set.sys().multipart(), &path);
        drive.write_metadata(&ctx, BUCKET.into(), location, metadata).await.unwrap();
    }
    for preflight in [true, false] {
        let scan = start_multipart_scan(&SLOTS, &ctx, preflight).await.unwrap();
        let error = set.read_multipart_upload_candidate(&scan, BUCKET, &path, None).await.unwrap_err();
        assert!(error.to_string().contains(&MultipartListingError::MultipartListingIdentity.to_string()));
        scan.close();
    }
}

#[tokio::test]
async fn a_request_disconnected_during_candidate_lookup_finishes_with_slow_down() {
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let (set, drives) = erasure_set();
    candidate_path(&set).await;
    for drive in &drives {
        drive.set_fault(Some(DriveFault::CancelMetadataRead));
    }
    let scan = start_multipart_scan(&SLOTS, &Ctx::background(), false).await.unwrap();
    let error = set.scan_multipart_uploads(&scan, BUCKET, 1, 2).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, SlowDown>(&error).is_some());
    assert!(scan.ctx.err().is_some());
    let after_disconnect = scan.list_dir(&*drives[0], BUCKET, "", set.sys()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, SlowDown>(&after_disconnect).is_some());
    scan.close();
}

#[tokio::test]
async fn certification_does_not_publish_a_candidate_after_quorum_tally_cancellation() {
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let (set, drives) = erasure_set();
    let path = candidate_path(&set).await;
    drives[0].set_fault(Some(DriveFault::CancelDuringMetadataQuorum));
    let scan = start_multipart_scan(&SLOTS, &Ctx::background(), false).await.unwrap();
    let error = set.read_multipart_upload_candidate(&scan, BUCKET, &path, None).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &s3lite_ctx::CtxError::Canceled), "{error:#}");
    assert!(scan.ctx.is_cancelled());
    scan.close();
}

#[tokio::test]
async fn scan_records_a_drive_that_went_offline_and_keeps_other_list_errors() {
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let (set, drives) = erasure_set();
    candidate_path(&set).await;
    drives[0].set_online(false);
    let scan = start_multipart_scan(&SLOTS, &Ctx::background(), false).await.unwrap();
    let listed = set.scan_multipart_uploads(&scan, BUCKET, 0, 0).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(scan.sets.lock()[0].uncovered_drives, [0]);
    drives[1].set_fault(Some(DriveFault::ListDirectory(StorageError::FileAccessDenied)));
    let error = scan.list_dir(&*drives[1], BUCKET, "", set.sys()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FileAccessDenied));
    scan.close();
}

#[tokio::test]
async fn dispatch_stops_when_the_request_is_cancelled_with_a_full_job_queue() {
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let (set, drives) = erasure_set();
    let path = candidate_path(&set).await;
    let source: Arc<dyn StorageAPI> = drives[0].clone();
    let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
    sender.send(ScanCandidate { path: path.clone(), source: source.clone() }).await.ok().unwrap();
    let scan = start_multipart_scan(&SLOTS, &Ctx::background(), false).await.unwrap();
    scan.ctx.cancel();
    let pending = HashMap::from([(path.clone(), source)]);
    ErasureObjects::dispatch_candidates(&scan, &pending, sender).await;
    assert_eq!(receiver.recv().await.unwrap().path, path);
    assert!(receiver.recv().await.is_none());
    scan.close();
}

#[tokio::test]
async fn directory_scan_reports_failure_to_open_an_object_directory() {
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let (set, drives) = erasure_set();
    let scan = start_multipart_scan(&SLOTS, &Ctx::background(), false).await.unwrap();
    assert!(scan.list_upload_dirs(&*drives[0], BUCKET, set.sys()).await.unwrap().is_empty());
    candidate_path(&set).await;
    drives[0].set_fault(Some(DriveFault::ListSubdirectory(StorageError::FileAccessDenied)));
    let error = scan.list_upload_dirs(&*drives[0], BUCKET, set.sys()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FileAccessDenied));
    scan.close();
}

#[tokio::test]
async fn a_scan_worker_stops_certifying_after_its_first_identity_error() {
    use crate::erasure_multipart_listing::scan_progress::ScanProgress;

    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let (set, drives) = erasure_set();
    let valid = candidate_path(&set).await;
    let ctx = Ctx::background();
    let damaged = valid.replacen(&set.get_multipart_sha_dir(BUCKET, OBJECT), &"0".repeat(64), 1);
    let location = StoragePath::new(set.sys().multipart(), &damaged);
    for drive in &drives {
        let metadata = drive.metadata(set.sys().multipart(), &valid).unwrap();
        drive.write_metadata(&ctx, BUCKET.into(), location.clone(), metadata).await.unwrap();
    }
    let preflight = start_multipart_scan(&SLOTS, &ctx, true).await.unwrap();
    let error = set.read_multipart_upload_candidate(&preflight, BUCKET, &damaged, None).await.unwrap_err();
    assert!(error.to_string().contains(&MultipartListingError::MultipartListingIdentity.to_string()));
    preflight.close();
    let scan = start_multipart_scan(&SLOTS, &ctx, false).await.unwrap();
    let (tx, rx) = tokio::sync::mpsc::channel(2);
    for path in [damaged, valid] {
        tx.send(ScanCandidate { path, source: drives[0].clone() }).await.ok().unwrap();
    }
    drop(tx);
    let progress = parking_lot::Mutex::new(ScanProgress { error: None, report: Default::default(), uploads: vec![] });
    set.scan_worker(&scan, BUCKET, &tokio::sync::Mutex::new(rx), &progress).await;
    let progress = progress.into_inner();
    assert!(progress.error.unwrap().to_string().contains(&MultipartListingError::MultipartListingIdentity.to_string()));
    assert!(progress.uploads.is_empty());
    scan.close();
}

#[tokio::test]
async fn a_copy_with_invalid_erasure_metadata_cannot_overrule_a_healthy_quorum() {
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let (set, drives) = erasure_set();
    let path = candidate_path(&set).await;
    let ctx = Ctx::background();
    let location = StoragePath::new(set.sys().multipart(), &path);
    let mut damaged = drives[0].metadata(set.sys().multipart(), &path).unwrap();
    damaged.erasure.distribution.clear();
    damaged.metadata.insert(MULTIPART_META_BUCKET.into(), "other-bucket".into());
    drives[0].write_metadata(&ctx, BUCKET.into(), location, damaged).await.unwrap();
    let scan = start_multipart_scan(&SLOTS, &ctx, false).await.unwrap();
    let (upload, found, legacy) = set.read_multipart_upload_candidate(&scan, BUCKET, &path, None).await.unwrap();
    assert!(found && !legacy);
    assert_eq!(upload.bucket, BUCKET);
    scan.close();
}

#[tokio::test]
async fn certification_rejects_legacy_and_other_bucket_copies_of_a_native_record() {
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let (set, drives) = erasure_set();
    let path = candidate_path(&set).await;
    let ctx = Ctx::background();
    let location = StoragePath::new(set.sys().multipart(), &path);
    let original = drives[0].metadata(set.sys().multipart(), &path).unwrap();
    let scan = start_multipart_scan(&SLOTS, &ctx, false).await.unwrap();
    for (other_bucket, other_object) in [("other-bucket", OBJECT), ("", "")] {
        let mut conflicting = original.clone();
        if other_bucket.is_empty() {
            conflicting.metadata.remove(MULTIPART_META_BUCKET);
            conflicting.metadata.remove(MULTIPART_META_OBJECT);
        } else {
            conflicting.metadata.insert(MULTIPART_META_BUCKET.into(), other_bucket.into());
            conflicting.metadata.insert(MULTIPART_META_OBJECT.into(), other_object.into());
        }
        drives[0].write_metadata(&ctx, BUCKET.into(), location.clone(), conflicting).await.unwrap();
        let error = set.read_multipart_upload_candidate(&scan, BUCKET, &path, None).await.unwrap_err();
        assert!(error.to_string().contains("inconsistent copies"), "{error:#}");
    }
    scan.close();
}

#[tokio::test]
async fn candidate_certification_requires_read_quorum_and_a_common_metadata_revision() {
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let (set, drives) = erasure_set();
    let path = candidate_path(&set).await;
    let ctx = Ctx::background();
    let scan = start_multipart_scan(&SLOTS, &ctx, false).await.unwrap();
    let location = StoragePath::new(set.sys().multipart(), &path);
    for (index, drive) in drives.iter().enumerate() {
        let mut metadata = drive.metadata(set.sys().multipart(), &path).unwrap();
        metadata.mod_time = Timestamp::from_secs_nanos(1_700_000_000 + index as i64, 0);
        drive.write_metadata(&ctx, BUCKET.into(), location.clone(), metadata).await.unwrap();
    }
    let split = set.read_multipart_upload_candidate(&scan, BUCKET, &path, None).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, InsufficientReadQuorum>(&split).is_some(), "{split:#}");
    for drive in &drives {
        drive.set_fault(Some(DriveFault::ReadMetadata(StorageError::DiskNotFound)));
    }
    let absent = set.read_multipart_upload_candidate(&scan, BUCKET, &path, None).await.unwrap_err();
    assert!(s3lite_errkit::has(&absent, &ErasureError::ReadQuorum), "{absent:#}");
    scan.close();
}

#[tokio::test]
async fn a_cancelled_worker_drains_already_queued_jobs_without_listings() {
    use crate::erasure_multipart_listing::scan_progress::ScanProgress;

    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let (set, drives) = erasure_set();
    let path = candidate_path(&set).await;
    let scan = start_multipart_scan(&SLOTS, &Ctx::background(), false).await.unwrap();
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    tx.send(ScanCandidate { path, source: drives[0].clone() }).await.ok().unwrap();
    drop(tx);
    scan.ctx.cancel();
    let progress = parking_lot::Mutex::new(ScanProgress { error: None, report: Default::default(), uploads: vec![] });
    set.scan_worker(&scan, BUCKET, &tokio::sync::Mutex::new(rx), &progress).await;
    let progress = progress.into_inner();
    assert!(progress.error.is_none() && progress.uploads.is_empty());
    scan.close();
}
