use super::*;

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
    assert!(s3lite_errkit::has(&error, &s3lite_erasure::cmd::ShardError::Invalid("no data shards")), "the split of the storage class leaves nothing to code: {error:#}");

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
    assert!(s3lite_errkit::has(&error, &s3lite_erasure::cmd::ShardError::Invalid("no data shards")), "the split of the storage class leaves nothing to code: {error:#}");
    assert_eq!(drives[0].staged_file_count(), 0, "the coder is needed before the first staged byte");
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
