use super::*;

#[tokio::test]
async fn a_metacache_block_read_as_a_version_reports_the_null_version() {
    let set = erasure_set((0..4).map(|_| missing_version()).collect());

    let written = set
        .put_metacache_object("blocks/0", &mut hello_body(), ObjectOptions { versioned: true, ..Default::default() })
        .await
        .unwrap();
    assert_eq!(written.version_id, NULL_VERSION_ID, "a versioned read of a block without a version id");
    assert_eq!(written.name, "blocks/0");
}

#[tokio::test]
async fn a_metacache_block_leaves_the_slot_of_an_absent_drive_without_a_shard() {
    let drives: Vec<_> = (0..3)
        .map(|_| Arc::new(drive::MetadataDrive::new(Err(StorageError::FileNotFound))))
        .collect();
    let set = erasure_set(vec![
        Some(drives[0].clone() as Arc<dyn StorageAPI>),
        None,
        Some(drives[1].clone() as Arc<dyn StorageAPI>),
        Some(drives[2].clone() as Arc<dyn StorageAPI>),
    ]);

    set.put_metacache_object("blocks/0", &mut hello_body(), ObjectOptions::default())
        .await
        .unwrap();

    for drive in &drives {
        let stored = drive
            .read_version(
                &Ctx::background(),
                VersionLoc {
                    path: StoragePath::new(set.sys().meta(), "blocks/0"),
                    ..Default::default()
                },
                ReadOptions::default(),
            )
            .await
            .unwrap();
        assert_eq!(stored.erasure.parity_blocks, 2, "the block keeps the layout of the set");
        assert_eq!(stored.size, 5, "every drive that is there holds a copy of the block");
    }
}

#[tokio::test]
async fn an_uploaded_object_keeps_the_index_its_writer_supplied() {
    let drives: Vec<_> = (0..4)
        .map(|_| Arc::new(drive::MetadataDrive::new(Err(StorageError::FileNotFound))))
        .collect();
    let set = erasure_set(drives.iter().map(|disk| Some(disk.clone() as Arc<dyn StorageAPI>)).collect());
    let index: Arc<dyn Fn() -> Vec<u8> + Send + Sync> = Arc::new(|| b"the-index-of-the-uploaded-part".to_vec());

    let options = ObjectOptions {
        versioned: true,
        index_cb: Some(index),
        ..Default::default()
    };
    set.put_object("reports", "report.csv", &mut hello_body(), options)
        .await
        .unwrap();

    let stored = drives[0]
        .read_version(
            &Ctx::background(),
            VersionLoc {
                path: StoragePath::new("reports", "report.csv"),
                ..Default::default()
            },
            ReadOptions::default(),
        )
        .await
        .unwrap();
    assert_eq!(stored.parts[0].index, b"the-index-of-the-uploaded-part", "every drive records the part index the writer of the upload handed the put");
}

#[tokio::test]
async fn a_metacache_block_that_loses_its_write_quorum_reports_the_coding_failure() {
    let drives: Vec<_> = (0..2)
        .map(|_| Arc::new(drive::MetadataDrive::new(Err(StorageError::FileNotFound))))
        .collect();
    let set = erasure_set(vec![Some(drives[0].clone() as Arc<dyn StorageAPI>), None, Some(drives[1].clone() as Arc<dyn StorageAPI>), None]);

    let error = set
        .put_metacache_object("blocks/0", &mut hello_body(), ObjectOptions::default())
        .await
        .unwrap_err();

    assert!(is_err_write_quorum(&error), "two of four drives cannot carry the parity of a metacache block: {error:#}");
    assert_eq!(drives[0].staged_file_count(), 0, "the block is not written anywhere once the coding gives up");
}

#[tokio::test]
async fn a_put_that_cannot_remove_the_revision_it_replaced_does_not_report_success() {
    let drives: Vec<_> = (0..4)
        .map(|_| Arc::new(drive::MetadataDrive::new(Err(StorageError::FileNotFound))))
        .collect();
    for drive in &drives {
        drive.reports_replaced_data_dir("the-replaced-revision");
        drive.refuse_replaced_data_dir_removal(StorageError::FaultyDisk);
    }
    let set = erasure_set(drives.iter().map(|disk| Some(disk.clone() as Arc<dyn StorageAPI>)).collect());

    let error = set
        .put_object(
            "reports",
            "report.csv",
            &mut hello_body(),
            ObjectOptions {
                versioned: true,
                ..Default::default()
            },
        )
        .await
        .unwrap_err();

    assert!(is_err_write_quorum(&error), "the version landed, but removing the revision it replaced lost its quorum on every drive: {error:#}");
    assert_eq!(drives[0].renamed_infos().len(), 1, "the new version was renamed into place before the cleanup gave up");
}

#[tokio::test]
async fn a_put_that_declares_a_negative_size_is_refused_before_anything_is_staged() {
    use crate::internal::hash;

    let set = erasure_set((0..4).map(|_| missing_version()).collect());
    let reader = hash::new_reader(
        &Ctx::background(),
        Box::new(hash::PlainReader(Box::new(Cursor::new(b"hello")))),
        hash::Options {
            md5_hex: ETAG.into(),
            size: -2,
            actual_size: 5,
            ..Default::default()
        },
    )
    .unwrap();
    let mut reader = new_put_obj_reader(Arc::new(reader));
    let error = set
        .put_object("reports", "report.csv", &mut reader, ObjectOptions::default())
        .await
        .unwrap_err();
    assert!(error.downcast_ref::<RequestError>().is_some(), "an unset size is an invalid argument, not a write: {error:#}");
}

#[tokio::test]
async fn a_put_that_asked_for_a_server_side_checksum_the_stream_never_computed_is_refused() {
    let set = erasure_set((0..4).map(|_| missing_version()).collect());
    let options = ObjectOptions {
        versioned: true,
        want_server_side_checksum_type: hash::CHECKSUM_CRC32_C,
        ..Default::default()
    };
    let error = set
        .put_object("reports", "report.csv", &mut hello_body(), options)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("server-side checksum missing"), "the write must not be committed without the checksum it asked for: {error:#}");
}

#[tokio::test]
async fn a_conditional_put_waits_for_the_namespace_lock_of_the_object() {
    use s3lite_kernel::domain::kernel::dynamic_timeouts::new_dynamic_timeout;
    use std::time::Duration;

    let mut set = erasure_set((0..4).map(|_| missing_version()).collect());
    Arc::get_mut(&mut set.deps).unwrap().operation_timeout =
        new_dynamic_timeout(Duration::from_millis(25), Duration::from_millis(10));
    let object = ObjectRef::new("reports", "report.csv");
    let lock = set.new_ns_lock(object.bucket, object.object);
    let held = lock.get_lock(&Ctx::background(), &set.deps.operation_timeout).await.unwrap();
    let release = scopeguard::guard((lock, held), |(lock, held)| lock.unlock_exclusive(held));

    let options = ObjectOptions {
        versioned: true,
        check_precond_fn: Some(Arc::new(|_| Box::pin(async { false }))),
        ..Default::default()
    };
    let error = set
        .put_object(object.bucket, object.object, &mut hello_body(), options)
        .await
        .unwrap_err();
    assert!(error.downcast_ref::<OperationTimedOut>().is_some(), "a precondition is checked under the write lock of the object: {error:#}");
    drop(release);
}

#[tokio::test]
async fn a_body_under_the_write_lock_of_the_object_waits_for_it() {
    use s3lite_kernel::domain::kernel::dynamic_timeouts::new_dynamic_timeout;
    use std::time::Duration;

    let mut set = erasure_set((0..4).map(|_| missing_version()).collect());
    Arc::get_mut(&mut set.deps).unwrap().operation_timeout =
        new_dynamic_timeout(Duration::from_millis(25), Duration::from_millis(10));
    let object = ObjectRef::new("reports", "report.csv");
    let lock = set.new_ns_lock(object.bucket, object.object);
    let held = lock.get_lock(&Ctx::background(), &set.deps.operation_timeout).await.unwrap();
    let release = scopeguard::guard((lock, held), |(lock, held)| lock.unlock_exclusive(held));

    let error = set
        .with_object_write_lock(object, false, &set.deps.operation_timeout, async { Ok::<(), anyhow::Error>(()) })
        .await
        .unwrap_err();
    assert!(error.downcast_ref::<OperationTimedOut>().is_some(), "the body never runs without the lock: {error:#}");
    assert!(
        set
            .with_object_write_lock(object, true, &set.deps.operation_timeout, async { Ok::<(), anyhow::Error>(()) })
            .await
            .is_ok(),
        "no_lock says the caller already holds it"
    );
    drop(release);
}

#[tokio::test]
async fn an_upload_that_cannot_take_the_write_lock_when_it_commits_leaves_no_object() {
    use s3lite_kernel::domain::kernel::dynamic_timeouts::new_dynamic_timeout;
    use std::time::Duration;

    let mut set = erasure_set((0..4).map(|_| missing_version()).collect());
    Arc::get_mut(&mut set.deps).unwrap().operation_timeout =
        new_dynamic_timeout(Duration::from_millis(25), Duration::from_millis(10));
    let object = ObjectRef::new("reports", "report.csv");
    let lock = set.new_ns_lock(object.bucket, object.object);
    let held = lock.get_lock(&Ctx::background(), &set.deps.operation_timeout).await.unwrap();
    let release = scopeguard::guard((lock, held), |(lock, held)| lock.unlock_exclusive(held));

    let error = set
        .put_object(object.bucket, object.object, &mut hello_body(), ObjectOptions::default())
        .await
        .unwrap_err();
    assert!(
        error.downcast_ref::<OperationTimedOut>().is_some(),
        "the bytes were staged, but the commit may not write the object without its lock: {error:#}"
    );
    drop(release);

    let absent = set.get_object_info(object.bucket, object.object, ObjectOptions::default()).await.unwrap_err();
    assert!(is_err_object_not_found(&absent), "{absent:#}");
}
