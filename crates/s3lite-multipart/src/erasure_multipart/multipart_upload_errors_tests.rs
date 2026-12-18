use super::*;

#[tokio::test]
async fn a_started_upload_stays_readable_after_losing_write_quorum() {
    let (set, drives) = erasure_set();
    let upload = set.new_multipart_upload(BUCKET, OBJECT, ObjectOptions::default()).await.unwrap();
    for drive in &drives[2..] {
        drive.set_fault(Some(DriveFault::ReadMetadata(StorageError::DiskNotFound)));
    }
    let upload = UploadRef::new(BUCKET, OBJECT, &upload.upload_id);
    let found = set.get_multipart_info(BUCKET, OBJECT, upload.upload_id, ObjectOptions::default()).await.unwrap();
    assert_eq!(found.upload_id, upload.upload_id);
    let error = set
        .put_object_part(PartRef { upload, part_id: 1 }, &mut upload_body(b"photo"), Default::default())
        .await
        .unwrap_err();
    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(&error).is_some(), "{error:#}");
}

#[tokio::test]
async fn an_invalid_abort_id_and_a_missing_parts_listing_return_typed_errors() {
    use base64::Engine as _;

    let (set, _) = erasure_set();
    let malformed = set.abort_multipart_upload(BUCKET, OBJECT, "not-base64!", Default::default()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, MalformedUploadID>(&malformed).is_some());
    let id = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode("deployment");
    let invalid = set.abort_multipart_upload(BUCKET, OBJECT, &id, Default::default()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, InvalidUploadID>(&invalid).is_some());
    let upload = UploadRef::new(BUCKET, OBJECT, &id);
    let missing = set
        .list_object_parts(upload, PartsPage { max_parts: 1, part_number_marker: 0 }, ObjectOptions::default())
        .await
        .unwrap_err();
    assert!(s3lite_errkit::find::<_, InvalidUploadID>(&missing).is_some(), "{missing:#}");
    let bad_read = set.get_multipart_info(BUCKET, OBJECT, "not-base64!", Default::default()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, InvalidUploadID>(&bad_read).is_some(), "{bad_read:#}");
}

#[tokio::test]
async fn unreadable_objects_and_missing_versions_fail_if_match_preconditions() {
    let (set, drives) = erasure_set();
    let version = "aedaa34d-3f25-4fe9-b892-fede2ac9e19c";
    let options = ObjectOptions {
        version_id: version.into(),
        has_if_match: true,
        check_precond_fn: Some(Arc::new(|_| Box::pin(async { true }))),
        ..Default::default()
    };
    for drive in &drives {
        drive.set_fault(Some(DriveFault::ReadMetadata(StorageError::FileVersionNotFound)));
    }
    let absent = set.new_multipart_upload(BUCKET, OBJECT, options.clone()).await.unwrap_err();
    assert!(is_err_version_not_found(&absent), "{absent:#}");
    for drive in &drives {
        drive.set_fault(Some(DriveFault::ReadMetadata(StorageError::FileAccessDenied)));
    }
    let refused = set.new_multipart_upload(BUCKET, OBJECT, options).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, PrefixAccessDenied>(&refused).is_some(), "{refused:#}");
}
#[tokio::test]
async fn a_negative_body_length_below_the_streaming_sentinel_is_rejected() {
    let (set, _) = erasure_set();
    let started = set.new_multipart_upload(BUCKET, OBJECT, Default::default()).await.unwrap();
    let upload = UploadRef::new(BUCKET, OBJECT, &started.upload_id);
    let mut body = upload_body_of_size(b"", -2);
    let error = set.put_object_part(PartRef { upload, part_id: 1 }, &mut body, Default::default()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "{error:#}");
}

#[tokio::test]
async fn a_part_cannot_be_written_if_the_stored_checksum_algorithm_is_unrecognized() {
    let (set, drives) = erasure_set();
    let started = set.new_multipart_upload(BUCKET, OBJECT, Default::default()).await.unwrap();
    let path = set.get_upload_id_dir(BUCKET, OBJECT, &started.upload_id);
    let ctx = Ctx::background();
    for drive in &drives {
        let mut meta = drive.metadata(set.sys().multipart(), &path).unwrap();
        meta.metadata.insert(hash::SRV_MULTIPART_CHECKSUM.get().into(), "UNRECOGNIZED".into());
        drive.write_metadata(&ctx, BUCKET.into(), StoragePath::new(set.sys().multipart(), &path), meta).await.unwrap();
    }
    let upload = UploadRef::new(BUCKET, OBJECT, &started.upload_id);
    let error = set
        .put_object_part(PartRef { upload, part_id: 1 }, &mut upload_body(b"photo"), Default::default())
        .await
        .unwrap_err();
    assert!(s3lite_errkit::find::<_, InvalidArgument>(&error).is_some(), "{error:#}");
    assert!(format!("{error:#}").contains("UNRECOGNIZED"), "{error:#}");
}

#[tokio::test]
async fn upload_metadata_from_an_incompatible_erasure_layout_cannot_form_quorum() {
    let (set, drives) = erasure_set();
    let started = set.new_multipart_upload(BUCKET, OBJECT, Default::default()).await.unwrap();
    let directory = set.get_upload_id_dir(BUCKET, OBJECT, &started.upload_id);
    let ctx = Ctx::background();
    for (index, drive) in drives.iter().enumerate() {
        let mut record = drive.metadata(set.sys().multipart(), &directory).unwrap();
        record.erasure = new_file_info(OBJECT, 5, 5).erasure;
        record.erasure.index = index + 1;
        record.size = 1024;
        assert!(record.is_valid());
        drive
            .write_metadata(&ctx, BUCKET.into(), StoragePath::new(set.sys().multipart(), &directory), record)
            .await
            .unwrap();
    }
    let error = set.get_multipart_info(BUCKET, OBJECT, &started.upload_id, Default::default()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, InsufficientReadQuorum>(&error).is_some(), "{error:#}");
}

#[tokio::test]
async fn split_upload_metadata_timestamps_cannot_yield_multipart_info() {
    let (set, drives) = erasure_set();
    let started = set.new_multipart_upload(BUCKET, OBJECT, Default::default()).await.unwrap();
    let directory = set.get_upload_id_dir(BUCKET, OBJECT, &started.upload_id);
    let ctx = Ctx::background();
    let location = StoragePath::new(set.sys().multipart(), &directory);
    for (index, drive) in drives.iter().enumerate() {
        let mut metadata = drive.metadata(set.sys().multipart(), &directory).unwrap();
        metadata.mod_time = Timestamp::from_secs_nanos(1_700_000_000 + index as i64, 0);
        drive.write_metadata(&ctx, BUCKET.into(), location.clone(), metadata).await.unwrap();
    }
    let error = set.get_multipart_info(BUCKET, OBJECT, &started.upload_id, Default::default()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, InsufficientReadQuorum>(&error).is_some(), "{error:#}");
}
#[tokio::test]
async fn an_unreadable_upload_volume_and_a_failed_metadata_write_keep_their_errors() {
    let (set, drives) = erasure_set();
    let started = set.new_multipart_upload(BUCKET, OBJECT, ObjectOptions::default()).await.unwrap();
    let no_audit = ObjectOptions { no_audit_log: true, ..Default::default() };
    for drive in &drives {
        drive.set_fault(Some(DriveFault::ReadMetadata(StorageError::VolumeNotFound)));
    }
    let missing_bucket =
        set.get_multipart_info(BUCKET, OBJECT, &started.upload_id, no_audit.clone()).await.unwrap_err();
    let bucket = s3lite_errkit::find::<_, BucketNotFound>(&missing_bucket).unwrap();
    assert_eq!(bucket.bucket, BUCKET);
    let unreadable_abort =
        set.abort_multipart_upload(BUCKET, OBJECT, &started.upload_id, no_audit.clone()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, BucketNotFound>(&unreadable_abort).is_some());

    for drive in &drives {
        drive.set_fault(Some(DriveFault::WriteMetadata(StorageError::DiskFull)));
    }
    let failed = set.new_multipart_upload(BUCKET, OBJECT, no_audit).await.unwrap_err();
    assert!(
        s3lite_errkit::has(&failed, &StorageError::DiskFull)
            || s3lite_errkit::find::<_, StorageFull>(&failed).is_some(),
        "{failed:#}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn aborting_before_the_part_rename_and_losing_its_temporary_file_return_distinct_errors() {
    for fault in [
        DriveFault::UploadRemovedBeforeRename,
        DriveFault::RenamePart(StorageError::FileNotFound),
        DriveFault::RenamePart(StorageError::DiskFull),
    ] {
        let (id, error) = fail_at_part_rename(fault).await;
        match fault {
            DriveFault::UploadRemovedBeforeRename => {
                assert_eq!(s3lite_errkit::find::<_, InvalidUploadID>(&error).unwrap().upload_id, id);
            }
            DriveFault::RenamePart(StorageError::FileNotFound) => {
                assert_eq!(s3lite_errkit::find::<_, IncompleteBody>(&error).unwrap().object, OBJECT);
            }
            DriveFault::RenamePart(StorageError::DiskFull) => {
                assert!(
                    s3lite_errkit::has(&error, &StorageError::DiskFull)
                        || s3lite_errkit::find::<_, StorageFull>(&error).is_some(),
                    "{error:#}"
                );
            }
            _ => unreachable!(),
        }
    }
}

async fn fail_at_part_rename(fault: DriveFault) -> (String, anyhow::Error) {
    let (set, drives) = erasure_set();
    let started = set.new_multipart_upload(BUCKET, OBJECT, Default::default()).await.unwrap();
    let upload = UploadRef::new(BUCKET, OBJECT, &started.upload_id);
    for drive in &drives {
        drive.set_fault(Some(fault));
    }
    let error = set
        .put_object_part(PartRef { upload, part_id: 1 }, &mut upload_body(b"photo"), Default::default())
        .await
        .unwrap_err();
    (started.upload_id, error)
}
async fn store_object_for_precondition(drives: &[Arc<MemoryDrive>], etag: &str) {
    let ctx = Ctx::background();
    let mut current = new_file_info(OBJECT, 2, 2);
    current.data_dir = "c0e4d279-1dbb-4092-a37e-352dfeffdd6e".into();
    current.mod_time = Timestamp::from_secs_nanos(1_700_000_000, 0);
    current.size = 78;
    current.metadata.insert("etag".into(), etag.into());
    for (index, drive) in drives.iter().enumerate() {
        current.erasure.index = index + 1;
        drive.write_metadata(&ctx, BUCKET.into(), StoragePath::new(BUCKET, OBJECT), current.clone()).await.unwrap();
    }
}

#[tokio::test]
async fn multipart_preconditions_are_checked_under_the_object_lock_before_metadata_is_written() {
    let (set, drives) = erasure_set();
    let expected_etag = "53ded2743d4768d8b88a9a21b656e69c";
    store_object_for_precondition(&drives, expected_etag).await;
    let usual = ObjectOptions {
        check_precond_fn: Some(Arc::new(move |info| Box::pin(async move { info.e_tag != expected_etag }))),
        has_if_match: true,
        ..Default::default()
    };
    let conflicting = ObjectOptions {
        check_precond_fn: Some(Arc::new(move |info| Box::pin(async move { info.e_tag == expected_etag }))),
        ..usual.clone()
    };
    let mismatch = set.new_multipart_upload(BUCKET, OBJECT, conflicting).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, PreConditionFailed>(&mismatch).is_some(), "{mismatch:#}");

    let started =
        set.new_multipart_upload(BUCKET, OBJECT, ObjectOptions { versioned: true, ..usual.clone() }).await.unwrap();
    let path = set.get_upload_id_dir(BUCKET, OBJECT, &started.upload_id);
    let recorded = drives[0].metadata(set.sys().multipart(), &path).unwrap();
    assert!(uuid::Uuid::parse_str(&recorded.version_id).is_ok());
    assert_eq!(drives[0].metadata(BUCKET, OBJECT).unwrap().metadata["etag"], expected_etag);

    let missing_key = "missing.jpg";
    let missing = set.new_multipart_upload(BUCKET, missing_key, usual.clone()).await.unwrap_err();
    assert!(is_err_object_not_found(&missing), "{missing:#}");
    let allow_missing = ObjectOptions { has_if_match: false, ..usual };
    assert!(!set.new_multipart_upload(BUCKET, missing_key, allow_missing).await.unwrap().upload_id.is_empty());
}

#[tokio::test]
async fn an_upload_does_not_start_on_a_set_with_more_drives_than_shard_numbers() {
    let (set, drives) = erasure_set();
    let slot = Some(drives[0].clone() as Arc<dyn StorageAPI>);
    let disks = vec![slot; 300];
    let set = ErasureObjects { set_drive_count: 300, get_disks: Arc::new(move || disks.clone()), ..set };

    let error = set.new_multipart_upload(BUCKET, OBJECT, Default::default()).await.unwrap_err();

    assert!(format!("{error:#}").contains("more drives than a shard number can name"), "{error:#}");
}
