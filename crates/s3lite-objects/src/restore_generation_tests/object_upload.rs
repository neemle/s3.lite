use super::*;
use crate::internal::hash;
use s3lite_ports::ports::object::ObjectRef;
use s3lite_time::Timestamp;
use s3lite_types::reloc::readers::{PutObjReader, new_put_obj_reader};
use std::io::Cursor;
use tokio::io::AsyncReadExt;

pub(super) const ETAG: &str = "5d41402abc4b2a76b9719d911017c592";

pub(crate) fn hello_body() -> PutObjReader {
    let data = b"hello";
    let reader = hash::new_reader(
        &Ctx::background(),
        Box::new(hash::PlainReader(Box::new(Cursor::new(data)))),
        hash::Options {
            md5_hex: ETAG.into(),
            size: data.len() as i64,
            actual_size: data.len() as i64,
            ..Default::default()
        },
    )
    .unwrap();
    new_put_obj_reader(Arc::new(reader))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_put_writes_inline_erasure_shards_that_a_versioned_get_can_decode() {
    let set = erasure_set((0..4).map(|_| missing_version()).collect());
    let at = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let options = ObjectOptions {
        versioned: true,
        m_time: at,
        ..Default::default()
    };
    let committed = set
        .put_object("reports", "report.csv", &mut hello_body(), options)
        .await
        .unwrap();
    assert!(!committed.version_id.is_empty());
    assert_eq!(committed.size, 5);
    assert_eq!(committed.mod_time, at);
    assert_eq!(committed.e_tag, ETAG);

    let options = ObjectOptions {
        versioned: true,
        version_id: committed.version_id.clone(),
        ..Default::default()
    };
    let object = ObjectRef::new("reports", "report.csv");
    let mut stream = set
        .get_object_n_info(object, None, &::http::HeaderMap::new(), options)
        .await
        .unwrap();
    assert_eq!(stream.obj_info.version_id, committed.version_id);
    let mut body = Vec::new();
    stream.reader.read_to_end(&mut body).await.unwrap();
    assert_eq!(body, b"hello");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_versioned_get_returns_exact_range_bytes_and_rejects_an_out_of_bounds_range() {
    let set = erasure_set((0..4).map(|_| missing_version()).collect());
    let versioned = ObjectOptions { versioned: true, ..Default::default() };
    let uploaded = set.put_object("reports", "report.csv", &mut hello_body(), versioned).await.unwrap();
    let options = ObjectOptions { versioned: true, version_id: uploaded.version_id, ..Default::default() };
    let object = ObjectRef::new("reports", "report.csv");
    let headers = ::http::HeaderMap::new();
    let range = parse_request_range_spec("bytes=1-3").unwrap();
    let mut stream = set.get_object_n_info(object, Some(&range), &headers, options.clone()).await.unwrap();
    let mut body = Vec::new();
    stream.reader.read_to_end(&mut body).await.unwrap();
    assert_eq!(body, b"ell");

    let outside = parse_request_range_spec("bytes=6-7").unwrap();
    let error = set.get_object_n_info(object, Some(&outside), &headers, options).await.err().unwrap();
    let range = error.downcast_ref::<InvalidRange>().expect("out-of-bounds request has a typed range error");
    assert_eq!(range.resource_size, 5);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_declined_read_releases_its_lock_and_the_lock_owner_can_read_the_same_version() {
    use std::time::Duration;

    let set = erasure_set((0..4).map(|_| missing_version()).collect());
    let versioned = ObjectOptions { versioned: true, ..Default::default() };
    let uploaded = set.put_object("reports", "report.csv", &mut hello_body(), versioned).await.unwrap();
    let versioned = ObjectOptions { versioned: true, version_id: uploaded.version_id, ..Default::default() };
    let object = ObjectRef::new("reports", "report.csv");
    let headers = ::http::HeaderMap::new();
    let denied = ObjectOptions {
        check_precond_fn: Some(Arc::new(|info| Box::pin(async move {
            assert_eq!(info.e_tag, ETAG);
            true
        }))),
        ..versioned.clone()
    };
    let error = set.get_object_n_info(object, None, &headers, denied).await.err().unwrap();
    assert!(error.downcast_ref::<PreConditionFailed>().is_some(), "{error:#}");

    let ctx = Ctx::background();
    let locker = set.new_ns_lock("reports", "report.csv");
    let locked = tokio::time::timeout(Duration::from_secs(3), locker.get_lock(&ctx, &set.deps.operation_timeout)).await.unwrap().unwrap();
    let _release = scopeguard::guard((locker, locked), |(locker, context)| locker.unlock_exclusive(context));
    let already_locked = ObjectOptions { no_lock: true, ..versioned };
    let read = set.get_object_n_info(object, None, &headers, already_locked);
    let mut stream = tokio::time::timeout(Duration::from_secs(3), read).await.unwrap().unwrap();
    let mut body = Vec::new();
    stream.reader.read_to_end(&mut body).await.unwrap();
    assert_eq!(body, b"hello");
}

#[tokio::test]
async fn a_put_precondition_failure_leaves_the_committed_version_unchanged() {
    let mut info = object_info();
    info.metadata.insert("etag".into(), "original".into());
    let set = erasure_set_with_version(&info);
    let options = ObjectOptions {
        check_precond_fn: Some(Arc::new(|found| {
            Box::pin(async move {
                assert_eq!(found.e_tag, "original");
                true
            })
        })),
        ..Default::default()
    };

    let error = set
        .put_object("reports", "report.csv", &mut hello_body(), options)
        .await
        .unwrap_err();
    assert!(error.downcast_ref::<PreConditionFailed>().is_some(), "{error:#}");
    let latest = set
        .get_object_info(
            "reports",
            "report.csv",
            ObjectOptions {
                versioned: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(latest.version_id, info.version_id);
    assert_eq!(latest.e_tag, "original");
    assert_eq!(latest.mod_time, info.mod_time);
}

#[tokio::test]
async fn a_metacache_object_follows_the_parity_of_the_configured_storage_class() {
    let drives: Vec<_> = (0..4)
        .map(|_| Arc::new(drive::MetadataDrive::new(Err(StorageError::FileNotFound))))
        .collect();
    let set = erasure_set_with_storage_class(drives.iter().map(|disk| Some(disk.clone() as Arc<dyn StorageAPI>)).collect(), 1);

    set.put_metacache_object("blocks/0", &mut hello_body(), ObjectOptions::default())
        .await
        .unwrap();

    let stored = drives[0]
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
    assert_eq!(stored.erasure.data_blocks, 3, "the configured parity leaves three data drives");
    assert_eq!(stored.erasure.parity_blocks, 1, "the storage class of the configuration decides");
}

#[tokio::test]
async fn a_metacache_block_keeps_the_index_its_writer_supplied() {
    let drives: Vec<_> = (0..4)
        .map(|_| Arc::new(drive::MetadataDrive::new(Err(StorageError::FileNotFound))))
        .collect();
    let set = erasure_set(drives.iter().map(|disk| Some(disk.clone() as Arc<dyn StorageAPI>)).collect());
    let index: Arc<dyn Fn() -> Vec<u8> + Send + Sync> = Arc::new(|| b"the-index-of-the-sealed-part".to_vec());

    set.put_metacache_object("blocks/0", &mut hello_body(), ObjectOptions { index_cb: Some(index), ..Default::default() })
        .await
        .unwrap();

    let stored = drives[0]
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
    assert_eq!(stored.parts[0].index, b"the-index-of-the-sealed-part", "the block carries the index the writer of the object handed the put");
}

#[tokio::test]
async fn a_metacache_block_of_a_class_whose_parity_leaves_no_data_drive_is_refused() {
    let drives: Vec<_> = (0..4)
        .map(|_| Arc::new(drive::MetadataDrive::new(Err(StorageError::FileNotFound))))
        .collect();
    let set = erasure_set_with_storage_class(drives.iter().map(|disk| Some(disk.clone() as Arc<dyn StorageAPI>)).collect(), 4);

    let Err(error) = set
        .put_metacache_object("blocks/0", &mut hello_body(), ObjectOptions::default())
        .await
    else {
        panic!("a layout with no data drive cannot be coded and must not be written");
    };
    assert!(s3lite_errkit::has(&error, &s3lite_erasure::cmd::ShardError::InvShardNum), "the split of the storage class leaves nothing to code: {error:#}");

    let error = drives[0]
        .read_xl(&Ctx::background(), set.sys().meta().to_string(), "blocks/0".to_string(), false)
        .await
        .unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FileNotFound), "the block was refused before the drives: {error:#}");
}

// A capacity-optimized class uses the configured parity as it stands, without capping it at half the
// set, so a parity of the whole set leaves no data drive: the put is refused where the coder of the
// new version is built, before a single byte of it is staged on a drive.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_object_of_a_capacity_optimized_class_whose_parity_leaves_no_data_drive_is_refused_before_anything_is_staged() {
    let drives: Vec<_> = (0..4)
        .map(|_| Arc::new(drive::MetadataDrive::new(Err(StorageError::FileNotFound))))
        .collect();
    let set = erasure_set_capacity_class(drives.iter().map(|disk| Some(disk.clone() as Arc<dyn StorageAPI>)).collect(), 4);

    let Err(error) = set
        .put_object("reports", "report.csv", &mut hello_body(), ObjectOptions::default())
        .await
    else {
        panic!("a layout with no data drive cannot be coded and must not be written");
    };
    assert!(s3lite_errkit::has(&error, &s3lite_erasure::cmd::ShardError::InvShardNum), "the split of the storage class leaves nothing to code: {error:#}");
    assert_eq!(drives[0].staged_file_count(), 0, "the coder is needed before the first staged byte");
}

fn block_body(data: Vec<u8>, promised: i64) -> PutObjReader {
    let reader = hash::new_reader(
        &Ctx::background(),
        Box::new(hash::PlainReader(Box::new(Cursor::new(data)))),
        hash::Options {
            size: promised,
            actual_size: promised,
            ..Default::default()
        },
    )
    .unwrap();
    new_put_obj_reader(Arc::new(reader))
}

#[tokio::test]
async fn a_metacache_block_that_sends_fewer_bytes_than_it_promised_is_refused() {
    let set = erasure_set((0..4).map(|_| missing_version()).collect());

    let Err(error) = set
        .put_metacache_object("blocks/0", &mut block_body(b"hello".to_vec(), 100), ObjectOptions::default())
        .await
    else {
        panic!("a block shorter than promised must not be stored");
    };
    assert!(s3lite_errkit::find::<_, IncompleteBody>(&error).is_some(), "{error:#}");
}

#[tokio::test]
async fn a_metacache_block_with_an_impossible_size_is_refused_before_the_drives_are_touched() {
    let drives: Vec<_> = (0..4)
        .map(|_| Arc::new(drive::MetadataDrive::new(Err(StorageError::FileNotFound))))
        .collect();
    let set = erasure_set(drives.iter().map(|disk| Some(disk.clone() as Arc<dyn StorageAPI>)).collect());

    let Err(error) = set
        .put_metacache_object("blocks/0", &mut block_body(b"hello".to_vec(), -2), ObjectOptions::default())
        .await
    else {
        panic!("a block with no possible size must be refused");
    };
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "{error:#}");
    let error = drives[0]
        .read_xl(&Ctx::background(), set.sys().meta().to_string(), "blocks/0".to_string(), false)
        .await
        .unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FileNotFound), "nothing was written: {error:#}");
}

#[tokio::test]
async fn a_metacache_block_as_large_as_an_erasure_block_is_written_through_the_shard_buffer_pool() {
    let drives: Vec<_> = (0..4)
        .map(|_| Arc::new(drive::MetadataDrive::new(Err(StorageError::FileNotFound))))
        .collect();
    let set = erasure_set(drives.iter().map(|disk| Some(disk.clone() as Arc<dyn StorageAPI>)).collect());
    let data = vec![7u8; s3lite_types::reloc::misc::BLOCK_SIZE_V2 as usize];

    set.put_metacache_object("blocks/0", &mut block_body(data.clone(), data.len() as i64), ObjectOptions::default())
        .await
        .unwrap();

    let stored = drives[0]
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
    assert_eq!(stored.size, data.len() as i64, "the whole block is stored");
}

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
