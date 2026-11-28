use super::*;

#[tokio::test]
async fn multipart_listing_returns_argument_and_drive_errors() {
    let (set, drives) = erasure_set();
    let args = ListUploadsArgs {
        bucket: BUCKET,
        prefix: OBJECT,
        key_marker: "",
        upload_id_marker: "",
        delimiter: "",
        max_uploads: 10,
    };
    let invalid = set.list_multipart_uploads(ListUploadsArgs { bucket: "?", ..args }).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, BucketNameInvalid>(&invalid).is_some(), "{invalid:#}");
    for drive in &drives {
        drive.set_fault(Some(DriveFault::ListDirectory(StorageError::FileAccessDenied)));
    }
    let denied = set.list_multipart_uploads_exact(args).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, PrefixAccessDenied>(&denied).is_some(), "{denied:#}");
}

#[tokio::test]
async fn legacy_listing_reports_failure_to_read_the_upload_initiation_time() {
    let (set, drives) = erasure_set();
    let started = set.new_multipart_upload(BUCKET, OBJECT, Default::default()).await.unwrap();
    let directory = set.get_upload_id_dir(BUCKET, OBJECT, &started.upload_id);
    let legacy = set.get_upload_id_dir(BUCKET, OBJECT, "af7a6c9f-12f7-4f8f-a329-8e85416b126c");
    for drive in &drives {
        let info = drive.metadata(set.sys().multipart(), &directory).unwrap();
        drive
            .write_metadata(&GLOBAL_CONTEXT, BUCKET.into(), StoragePath::new(set.sys().multipart(), &legacy), info)
            .await
            .unwrap();
        drive.set_fault(Some(DriveFault::ReadMetadata(StorageError::FileAccessDenied)));
    }
    let args = ListUploadsArgs {
        bucket: BUCKET,
        prefix: OBJECT,
        key_marker: "",
        upload_id_marker: "",
        delimiter: "",
        max_uploads: 10,
    };
    let denied = set.list_multipart_uploads_exact(args).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, PrefixAccessDenied>(&denied).is_some(), "{denied:#}");
}
async fn assert_initial_upload_metadata(set: &ErasureObjects, upload: UploadRef<'_>) {
    let info = set.get_multipart_info(BUCKET, OBJECT, upload.upload_id, ObjectOptions::default()).await.unwrap();
    assert_eq!(info.user_defined[MULTIPART_META_OBJECT], OBJECT);
    assert_eq!(info.user_defined["content-type"], "image/jpeg");
    let empty_page = set
        .list_object_parts(upload, PartsPage { part_number_marker: 0, max_parts: 0 }, ObjectOptions::default())
        .await
        .unwrap();
    assert_eq!((empty_page.upload_id.as_str(), empty_page.max_parts), (upload.upload_id, 0));
    assert!(empty_page.parts.is_empty());
}

async fn assert_part_pagination(set: &ErasureObjects, upload: UploadRef<'_>) {
    for (marker, expected, truncated) in [(0, 1, true), (1, 2, false)] {
        let page = set
            .list_object_parts(upload, PartsPage { part_number_marker: marker, max_parts: 1 }, ObjectOptions::default())
            .await
            .unwrap();
        assert_eq!(page.parts.len(), 1);
        assert_eq!(page.parts[0].part_number, expected);
        assert_eq!(page.is_truncated, truncated);
        assert_eq!(page.next_part_number_marker, if truncated { expected } else { 0 });
    }
    for marker in [2, 10] {
        let page = set
            .list_object_parts(upload, PartsPage { part_number_marker: marker, max_parts: 1 }, ObjectOptions::default())
            .await
            .unwrap();
        assert!(page.parts.is_empty());
        assert!(!page.is_truncated);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn uploaded_parts_can_be_paged_and_completed_with_the_selected_part() {
    let (set, drives) = erasure_set();
    let (id, first) = upload_with_part(&set, b"abc").await;
    let upload = UploadRef::new(BUCKET, OBJECT, &id);
    let upload_path = set.get_upload_id_dir(BUCKET, OBJECT, &id);
    assert_initial_upload_metadata(&set, upload).await;
    let second = set
        .put_object_part(PartRef { upload, part_id: 2 }, &mut upload_body(b"def"), Default::default())
        .await
        .unwrap();
    assert_eq!(first.e_tag, "900150983cd24fb0d6963f7d28e17f72");
    assert_eq!(second.e_tag, "4ed9407630eb1000c0f6b63842defa7d");
    assert_part_pagination(&set, upload).await;
    let selected = [CompletePart { part_number: 2, e_tag: second.e_tag, ..Default::default() }];
    let completed = set.complete_multipart_upload(upload, &selected, ObjectOptions::default()).await.unwrap();
    assert_eq!(completed.size, 3);
    assert_eq!(completed.e_tag, "82d8d194cafa1717002b0d6fdaa24106-1");
    assert!(completed.is_latest);
    for drive in drives {
        let stored = drive.metadata(BUCKET, OBJECT).unwrap();
        assert_eq!(stored.parts.iter().map(|part| part.number).collect::<Vec<_>>(), [2]);
        assert!(drive.metadata(set.sys().multipart(), &upload_path).is_none());
    }
}

#[tokio::test]
async fn abort_removes_an_upload_from_exact_listing_and_refuses_an_already_missing_upload() {
    let (set, drives) = erasure_set();
    let started = set.new_multipart_upload(BUCKET, OBJECT, ObjectOptions::default()).await.unwrap();
    let path = set.get_upload_id_dir(BUCKET, OBJECT, &started.upload_id);
    let arguments = ListUploadsArgs {
        bucket: BUCKET,
        prefix: OBJECT,
        key_marker: "",
        upload_id_marker: "",
        delimiter: "",
        max_uploads: 10,
    };
    let list = set.list_multipart_uploads(arguments).await.unwrap();
    assert_eq!(list.uploads.len(), 1);
    assert_eq!(list.uploads[0].upload_id, started.upload_id);

    set.abort_multipart_upload(BUCKET, OBJECT, &started.upload_id, ObjectOptions::default()).await.unwrap();
    assert!(set.list_multipart_uploads(arguments).await.unwrap().uploads.is_empty());
    assert!(drives.iter().all(|drive| drive.metadata(set.sys().multipart(), &path).is_none()));
    let error =
        set.abort_multipart_upload(BUCKET, OBJECT, &started.upload_id, ObjectOptions::default()).await.unwrap_err();
    let missing = s3lite_errkit::find::<_, InvalidUploadID>(&error).unwrap();
    assert_eq!(missing.upload_id, started.upload_id);
}

#[tokio::test]
async fn scanning_lists_this_bucket_and_reports_historical_uploads_at_preflight() {
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let ctx = Ctx::background();
    let (set, drives) = erasure_set();
    let upload = set.new_multipart_upload(BUCKET, OBJECT, Default::default()).await.unwrap();
    set.new_multipart_upload("backup", OBJECT, Default::default()).await.unwrap();
    let native_path = set.get_upload_id_dir(BUCKET, OBJECT, &upload.upload_id);
    let historical_path = set.get_upload_id_dir(BUCKET, OBJECT, "fd2319c1-d20a-4759-9631-91a06132e390");
    let recorded_time = Timestamp::from_secs_nanos(1_700_000_000, 0);
    for drive in &drives {
        let mut metadata = drive.metadata(set.sys().multipart(), &native_path).unwrap();
        metadata.metadata.remove(MULTIPART_META_BUCKET);
        metadata.metadata.remove(MULTIPART_META_OBJECT);
        metadata.mod_time = recorded_time;
        let path = StoragePath::new(set.sys().multipart(), &historical_path);
        drive.write_metadata(&ctx, BUCKET.into(), path, metadata).await.unwrap();
    }

    let listed = scan_stored_multipart_uploads(&SLOTS, &ctx, BUCKET, &[(0, 0, &set)]).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!((listed[0].bucket.as_str(), listed[0].object.as_str()), (BUCKET, OBJECT));
    assert_eq!(listed[0].upload_id, upload.upload_id);

    let preflight = start_multipart_scan(&SLOTS, &ctx, true).await.unwrap();
    let uploads = set.scan_multipart_uploads(&preflight, "", 0, 0).await.unwrap();
    assert!(uploads.is_empty());
    let report = preflight.sets.lock()[0].clone();
    preflight.close();
    assert_eq!((report.scanned_drives, report.candidates, report.legacy_uploads), (4, 3, 1));
    assert_eq!(report.oldest_legacy, recorded_time);
}

#[tokio::test]
async fn multipart_scan_rejects_inconsistent_copies_and_reports_the_scan_budget() {
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let ctx = Ctx::background();
    let (set, drives) = erasure_set();
    let upload = set.new_multipart_upload(BUCKET, OBJECT, ObjectOptions::default()).await.unwrap();
    set.new_multipart_upload(BUCKET, "second.jpg", ObjectOptions::default()).await.unwrap();
    let path = set.get_upload_id_dir(BUCKET, OBJECT, &upload.upload_id);
    let drive = &drives[0];
    let mut metadata = drive.metadata(set.sys().multipart(), &path).unwrap();
    metadata.metadata.insert(MULTIPART_META_OBJECT.into(), "other.jpg".into());
    drive.write_metadata(&ctx, BUCKET.into(), StoragePath::new(set.sys().multipart(), &path), metadata).await.unwrap();

    let scan = start_multipart_scan(&SLOTS, &ctx, false).await.unwrap();
    let conflict = set.read_multipart_upload_candidate(&scan, BUCKET, &path, None).await.unwrap_err();
    assert!(conflict.to_string().contains("inconsistent copies"));
    assert!(conflict.to_string().contains(&path));

    scan.remaining.store(1, Ordering::SeqCst);
    let exhausted = scan.list_dir(&**drive, BUCKET, "", set.sys()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, SlowDown>(&exhausted).is_some());
    let refused = set.scan_multipart_uploads(&scan, BUCKET, 0, 0).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, SlowDown>(&refused).is_some());
    assert_eq!(scan.sets.lock()[0].uncovered_drives, [0, 1, 2, 3]);
    scan.close();
}
#[tokio::test]
async fn exact_upload_listing_uses_the_supplied_time_and_id_markers() {
    let (set, _) = erasure_set();
    let first_time = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let second_time = Timestamp::from_secs_nanos(1_700_000_001, 0);
    let second = initiate_at(&set, second_time).await;
    let first = initiate_at(&set, first_time).await;
    let args = ListUploadsArgs {
        bucket: BUCKET,
        prefix: OBJECT,
        key_marker: "",
        upload_id_marker: "",
        delimiter: "",
        max_uploads: 1,
    };
    let first_page = set.list_multipart_uploads_exact(args).await.unwrap();
    assert_eq!(first_page.uploads[0].upload_id, first);
    assert_eq!(first_page.uploads[0].initiated, first_time);
    assert!(first_page.is_truncated);
    assert_eq!(first_page.next_upload_id_marker, first);

    let next = set
        .list_multipart_uploads_exact(ListUploadsArgs { upload_id_marker: &first_page.next_upload_id_marker, ..args })
        .await
        .unwrap();
    assert_eq!(next.uploads[0].upload_id, second);
    assert_eq!(next.uploads[0].initiated, second_time);
    assert!(!next.is_truncated);
    assert!(next.next_upload_id_marker.is_empty());
}

async fn initiate_at(set: &ErasureObjects, time: Timestamp) -> String {
    let options = ObjectOptions { m_time: time, ..Default::default() };
    set.new_multipart_upload(BUCKET, OBJECT, options).await.unwrap().upload_id
}
