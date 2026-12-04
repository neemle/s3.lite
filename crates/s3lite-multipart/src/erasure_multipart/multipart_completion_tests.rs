use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_replica_content_conflict_keeps_the_upload_and_releases_the_object_lock() {
    let (set, drives) = erasure_set();
    let (id, part) = upload_with_part(&set, b"photo").await;
    let upload = UploadRef::new(BUCKET, OBJECT, &id);
    let parts = [part];
    let options = ObjectOptions {
        replica_lock_reconcile: true,
        replica_object_info: Some(Arc::new(|_, _, _, _| Box::pin(async { Err(ObjectNotFound::default().into()) }))),
        replica_content_guard: Some(Arc::new(|_, bucket, object, incoming, _| {
            assert_eq!(incoming.size, 5);
            Box::pin(async move { Err(ObjectLocked { bucket, object, ..Default::default() }.into()) })
        })),
        ..Default::default()
    };
    let refused = set.complete_multipart_upload(upload, &parts, options).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, ObjectLocked>(&refused).is_some());
    assert!(drives.iter().all(|drive| drive.metadata(BUCKET, OBJECT).is_none()));
    assert!(set.get_multipart_info(BUCKET, OBJECT, &id, ObjectOptions::default()).await.is_ok());
    let completed = set.complete_multipart_upload(upload, &parts, ObjectOptions::default()).await.unwrap();
    assert_eq!(completed.size, 5);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn completion_rejects_a_part_number_that_the_client_never_uploaded() {
    let (set, drives) = erasure_set();
    let (id, mut part) = upload_with_part(&set, b"photo").await;
    part.part_number = 2;
    let upload = UploadRef::new(BUCKET, OBJECT, &id);
    let error = set.complete_multipart_upload(upload, &[part], ObjectOptions::default()).await.unwrap_err();
    assert_eq!(s3lite_errkit::find::<_, InvalidPart>(&error).unwrap().part_number, 2);
    assert!(drives.iter().all(|drive| drive.metadata(BUCKET, OBJECT).is_none()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn replacing_an_unversioned_object_reports_failure_to_remove_old_shards() {
    let (set, drives) = erasure_set();
    let (first, part) = upload_with_part(&set, b"first image").await;
    set.complete_multipart_upload(UploadRef::new(BUCKET, OBJECT, &first), &[part], ObjectOptions::default())
        .await
        .unwrap();
    let (second, part) = upload_with_part(&set, b"replacement").await;
    for drive in &drives {
        drive.set_fault(Some(DriveFault::RemovePreviousData(StorageError::FileAccessDenied)));
    }
    let error = set
        .complete_multipart_upload(UploadRef::new(BUCKET, OBJECT, &second), &[part], ObjectOptions::default())
        .await
        .unwrap_err();
    assert!(s3lite_errkit::find::<_, PrefixAccessDenied>(&error).is_some(), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn completion_returns_the_new_metadata_when_renamed_drives_go_offline() {
    let (set, drives) = erasure_set();
    let (id, part) = upload_with_part(&set, b"photo").await;
    for drive in &drives {
        drive.set_fault(Some(DriveFault::OfflineAfterRename));
    }
    let options = ObjectOptions { speedtest: true, ..Default::default() };
    let completed = set.complete_multipart_upload(UploadRef::new(BUCKET, OBJECT, &id), &[part], options).await.unwrap();
    assert_eq!((completed.name.as_str(), completed.size), (OBJECT, 5));
    assert!(completed.is_latest);
    assert!(drives.iter().all(|drive| !drive.is_online()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_versioned_upload_keeps_its_version_under_a_caller_held_lock() {
    let (set, drives) = erasure_set();
    let lock = set.new_ns_lock(BUCKET, OBJECT);
    let held = lock.get_lock(&GLOBAL_CONTEXT, &set.deps.operation_timeout).await.unwrap();
    let options = ObjectOptions {
        versioned: true,
        no_lock: true,
        check_precond_fn: Some(Arc::new(|_| Box::pin(async { false }))),
        ..Default::default()
    };
    let started = set.new_multipart_upload(BUCKET, OBJECT, options.clone()).await.unwrap();
    let path = set.get_upload_id_dir(BUCKET, OBJECT, &started.upload_id);
    let version = drives[0].metadata(set.sys().multipart(), &path).unwrap().version_id;
    let upload = UploadRef::new(BUCKET, OBJECT, &started.upload_id);
    let stored =
        set.put_object_part(PartRef { upload, part_id: 1 }, &mut upload_body(b"photo"), options.clone()).await.unwrap();
    let part = CompletePart { part_number: 1, e_tag: stored.e_tag, ..Default::default() };
    let completed = set.complete_multipart_upload(upload, &[part], options).await.unwrap();
    lock.unlock_exclusive(held);
    assert_eq!(completed.version_id, version);
    assert!(uuid::Uuid::parse_str(&version).is_ok());
    assert!(drives.iter().all(|drive| drive.metadata(BUCKET, OBJECT).unwrap().versioned));
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn multipart_operations_preserve_timeouts_from_the_object_namespace_lock() {
    let (mut set, _) = erasure_set();
    let timeout = Duration::from_millis(20);
    Arc::get_mut(&mut set.deps).unwrap().operation_timeout = new_dynamic_timeout(timeout, timeout);
    let (id, part) = upload_with_part(&set, b"photo").await;
    let upload = UploadRef::new(BUCKET, OBJECT, &id);
    let lock = set.new_ns_lock(BUCKET, OBJECT);
    let held = lock.get_lock(&GLOBAL_CONTEXT, &set.deps.operation_timeout).await.unwrap();
    let condition =
        ObjectOptions { check_precond_fn: Some(Arc::new(|_| Box::pin(async { false }))), ..Default::default() };
    let initiation = set.new_multipart_upload(BUCKET, OBJECT, condition.clone()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, OperationTimedOut>(&initiation).is_some(), "{initiation:#}");
    for options in [condition, ObjectOptions::default()] {
        let error = set.complete_multipart_upload(upload, std::slice::from_ref(&part), options).await.unwrap_err();
        assert!(s3lite_errkit::find::<_, OperationTimedOut>(&error).is_some(), "{error:#}");
    }
    lock.unlock_exclusive(held);
    let completed = set.complete_multipart_upload(upload, &[part], Default::default()).await.unwrap();
    assert_eq!(completed.size, 5);
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failed_parts_reads_and_final_rename_leave_the_object_unpublished() {
    let (set, drives) = erasure_set();
    let (id, part) = upload_with_part(&set, b"photo").await;
    let upload = UploadRef::new(BUCKET, OBJECT, &id);
    let selected = [part];
    let options = ObjectOptions { no_audit_log: true, ..Default::default() };
    let page = PartsPage { part_number_marker: 0, max_parts: 1 };
    for drive in &drives {
        drive.set_fault(Some(DriveFault::ListDirectory(StorageError::FileAccessDenied)));
    }
    let listing_error = set.list_object_parts(upload, page, options.clone()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, PrefixAccessDenied>(&listing_error).is_some(), "{listing_error:#}");
    for drive in &drives {
        drive.set_fault(Some(DriveFault::ReadPartMetadata(StorageError::FileAccessDenied)));
    }
    let read_error = set.list_object_parts(upload, page, options.clone()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, PrefixAccessDenied>(&read_error).is_some(), "{read_error:#}");

    for drive in &drives {
        drive.set_fault(Some(DriveFault::RenameObject(StorageError::DiskFull)));
    }
    let rename_error = set.complete_multipart_upload(upload, &selected, options).await.unwrap_err();
    assert!(
        s3lite_errkit::has(&rename_error, &StorageError::DiskFull)
            || s3lite_errkit::find::<_, StorageFull>(&rename_error).is_some(),
        "{rename_error:#}"
    );
    assert!(drives.iter().all(|drive| drive.metadata(BUCKET, OBJECT).is_none()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_files_of_a_part_the_completion_leaves_out_do_not_move_in_with_the_object() {
    let (set, drives) = erasure_set();
    let (id, _) = upload_with_part(&set, b"the part the request leaves out").await;
    let upload = UploadRef::new(BUCKET, OBJECT, &id);
    let second = set
        .put_object_part(PartRef { upload, part_id: 2 }, &mut upload_body(b"the named part"), Default::default())
        .await
        .unwrap();
    let selected = [CompletePart { part_number: 2, e_tag: second.e_tag, ..Default::default() }];
    let completed = set.complete_multipart_upload(upload, &selected, ObjectOptions::default()).await.unwrap();
    assert_eq!(completed.size, 14);

    for drive in &drives {
        let kept = drive.files_under(BUCKET, OBJECT);
        assert!(
            !kept.iter().any(|file| file.ends_with("/part.1") || file.ends_with("/part.1.meta")),
            "the part the request left out must not stay with the object: {kept:?}"
        );
    }
    assert!(
        drives.iter().any(|drive| drive.files_under(BUCKET, OBJECT).iter().any(|file| file.ends_with("/part.2"))),
        "the part the request names is kept with the object"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_completion_cleans_the_named_parts_when_the_upload_directory_cannot_be_listed() {
    let (set, drives) = erasure_set();
    let (id, _) = upload_with_part(&set, b"the part the request leaves out").await;
    let upload = UploadRef::new(BUCKET, OBJECT, &id);
    let second = set
        .put_object_part(PartRef { upload, part_id: 2 }, &mut upload_body(b"the named part"), Default::default())
        .await
        .unwrap();
    for drive in drives.iter().take(3) {
        drive.set_fault(Some(DriveFault::ListDirectory(StorageError::FileAccessDenied)));
    }
    let selected = [CompletePart { part_number: 2, e_tag: second.e_tag, ..Default::default() }];
    let completed = set.complete_multipart_upload(upload, &selected, ObjectOptions::default()).await.unwrap();
    assert_eq!(completed.size, 14);
    for drive in &drives {
        let kept = drive.files_under(BUCKET, OBJECT);
        assert!(
            !kept.iter().any(|file| file.ends_with("/part.2.meta")),
            "the metadata of the part the request names is cleaned even without the listing: {kept:?}"
        );
    }
}
