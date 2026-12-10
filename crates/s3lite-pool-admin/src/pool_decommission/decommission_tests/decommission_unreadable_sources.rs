use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_volume_removed_from_all_source_drives_can_be_retired() {
    let pools = configured_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
        |pool, _, drive| {
            if pool == 0 {
                drive.walk_failures.get_mut().push_back(StorageError::VolumeNotFound);
            }
        },
    );
    let ctx = Ctx::background();
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();
    pools.pool_meta.write().queue_buckets(0, &[photos()]);
    let mut removed = TestDrive::new("/data/removed-volume");
    removed.failure = Some(StorageError::VolumeNotFound);
    let disk: Arc<dyn StorageAPI> = Arc::new(removed);
    assert!(pools.check_drive_empty(&ctx, &disk, &photos()).await.unwrap());

    pools.decommission_in_background(&ctx, 0).await.unwrap();

    assert!(pools.pool_meta.read().is_bucket_decommissioned(0, MOVING_BUCKET));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unreadable_usage_cache_does_not_strand_the_system_metadata_bucket() {
    let key = format!("{}/{}", crate::BUCKET_META_PREFIX, crate::DATA_USAGE_CACHE_NAME);
    let pools = configured_memory_pools(2, &[], |pool, _, drive| {
        if pool == 0 {
            let denied = Some((key.clone(), StorageError::DiskAccessDenied));
            drive.version_read_failure = denied.clone();
            drive.raw_read_failure = denied;
        }
    });
    let ctx = Ctx::background();
    let bucket = DecomBucketInfo {
        name: pools.sys().meta().into(),
        prefix: crate::BUCKET_META_PREFIX.into(),
    };
    crate::save_config(&ctx, pools.server_pools[0].as_ref(), &key, b"cached usage")
        .await
        .unwrap();
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();

    assert_eq!(
        pools
            .decommission_pool_walk(&ctx, 0, &pools.server_pools[0], &bucket)
            .await
            .unwrap(),
        0
    );
    pools.check_after_decom_bucket(&ctx, 0, &bucket).await.unwrap();

    let config = crate::read_config_with_metadata(&ctx, pools.server_pools[1].as_ref(), &key, Default::default()).await;
    assert!(matches!(config, Err(error) if s3lite_errkit::has(&error, &crate::ConfigError::NotFound)));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unreadable_bucket_metadata_object_keeps_the_system_bucket_pending() {
    let key = format!("{}/{MOVING_BUCKET}/.metadata.bin", crate::BUCKET_META_PREFIX);
    let pools = configured_memory_pools(2, &[], |pool, _, drive| {
        if pool == 0 {
            let denied = Some((key.clone(), StorageError::DiskAccessDenied));
            drive.version_read_failure = denied.clone();
            drive.raw_read_failure = denied;
        }
    });
    let ctx = Ctx::background();
    let bucket = DecomBucketInfo {
        name: pools.sys().meta().into(),
        prefix: crate::BUCKET_META_PREFIX.into(),
    };
    crate::save_config(&ctx, pools.server_pools[0].as_ref(), &key, b"bucket metadata")
        .await
        .unwrap();
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();
    pools.pool_meta.write().queue_buckets(0, std::slice::from_ref(&bucket));

    let error = pools.decommission_in_background(&ctx, 0).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::DiskAccessDenied), "{error:#}");
    assert_eq!(pools.pool_meta.read().pending_buckets(0)[0].string(), bucket.string());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn decommission_applies_due_expiry_before_retiring_a_source_version() {
    let pools = in_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
    );
    let ctx = Ctx::background();
    set_lifecycle(&pools, MOVING_BUCKET, EXPIRE_ARCHIVE);
    let events = record_notifications(&pools);
    write_moving_object_at(&pools, &ctx, Timestamp::from_secs_nanos(1_700_000_000, 0)).await;
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();

    tokio::time::timeout(
        std::time::Duration::from_secs(3),
        pools.decommission_pool(&ctx, 0, &pools.server_pools[0], &photos()),
    )
    .await
    .unwrap()
    .unwrap();
    assert_expired_from_pools(&pools, &ctx).await;
    assert_eq!(events.0.lock()[0].object.name, MOVING_OBJECT);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn decommission_expires_all_versions_when_the_key_has_no_remote_copy() {
    let pools = in_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
    );
    let ctx = Ctx::background();
    set_lifecycle(&pools, MOVING_BUCKET, EXPIRE_ALL_ARCHIVE_VERSIONS);
    record_notifications(&pools);
    write_moving_object_at(&pools, &ctx, Timestamp::from_secs_nanos(1_700_000_000, 0)).await;
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();

    pools
        .decommission_pool(&ctx, 0, &pools.server_pools[0], &photos())
        .await
        .unwrap();

    assert_expired_from_pools(&pools, &ctx).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn decommission_moves_data_when_current_expiry_would_only_create_a_marker() {
    let pools = in_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
    );
    let ctx = Ctx::background();
    set_lifecycle(&pools, MOVING_BUCKET, EXPIRE_ARCHIVE);
    let original = write_moving_object_at(&pools, &ctx, Timestamp::from_secs_nanos(1_700_000_000, 0)).await;
    enable_versioning(&pools, MOVING_BUCKET);
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();

    let bucket = photos();
    tokio::time::timeout(
        std::time::Duration::from_secs(3),
        pools.decommission_pool(&ctx, 0, &pools.server_pools[0], &bucket),
    )
    .await
    .unwrap()
    .unwrap();

    assert_object_moved(&pools, &original).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn decommission_preserves_an_expired_key_whose_other_pool_has_a_tiered_version() {
    let pools = in_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
    );
    let ctx = Ctx::background();
    let older = write_tiered_revision(&pools, &ctx, 1, MOVING_OBJECT).await;
    let current = write_moving_object_at(&pools, &ctx, Timestamp::from_secs_nanos(1_700_086_400, 0)).await;
    set_lifecycle(&pools, MOVING_BUCKET, EXPIRE_ALL_ARCHIVE_VERSIONS);
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();

    pools
        .decommission_pool(&ctx, 0, &pools.server_pools[0], &photos())
        .await
        .unwrap();

    assert_object_moved(&pools, &current).await;
    let options = crate::ObjectOptions {
        version_id: older.version_id,
        ..Default::default()
    };
    let remote = pools.server_pools[1]
        .get_object_info(&ctx, MOVING_BUCKET, MOVING_OBJECT, options)
        .await
        .unwrap();
    assert_eq!(remote.transitioned_object.name, older.transitioned_obj_name);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn decommission_expires_a_restored_copy_and_keeps_the_tier_reference() {
    let pools = in_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
    );
    let ctx = Ctx::background();
    let lifecycle = EXPIRE_ARCHIVE.replace("<Prefix>archive/</Prefix>", "<Prefix>ordinary/</Prefix>");
    set_lifecycle(&pools, MOVING_BUCKET, &lifecycle);
    record_notifications(&pools);
    let restored = write_expired_restore(&pools, &ctx).await;
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();

    pools
        .decommission_pool(&ctx, 0, &pools.server_pools[0], &photos())
        .await
        .unwrap();

    let options = crate::ObjectOptions {
        version_id: TIERED_ID.into(),
        ..Default::default()
    };
    let moved = pools.server_pools[1]
        .get_object_info(&ctx, MOVING_BUCKET, TIERED_OBJECT, options.clone())
        .await
        .unwrap();
    assert_eq!(moved.transitioned_object.version_id, restored.transition_version_id);
    let absent = pools.server_pools[0]
        .get_object_info(&ctx, MOVING_BUCKET, TIERED_OBJECT, options)
        .await
        .unwrap_err();
    assert!(crate::is_err_version_not_found(&absent));
}

#[tokio::test]
async fn a_stopped_decommission_leaves_the_next_bucket_pending() {
    let pools = offline_pools(2);
    let ctx = Ctx::background().child();
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    let bucket = photos();
    pools.pool_meta.write().decommission(0, space).unwrap();
    pools.pool_meta.write().queue_buckets(0, std::slice::from_ref(&bucket));
    ctx.cancel();

    let failure = pools.decommission_in_background(&ctx, 0).await.unwrap_err();
    assert!(s3lite_ctx::is_canceled(&failure));
    assert!(pools.verify_decommission(&Ctx::background(), &ctx, 0).await);
    assert_eq!(pools.pool_meta.read().pending_buckets(0)[0].name, bucket.name);
}
