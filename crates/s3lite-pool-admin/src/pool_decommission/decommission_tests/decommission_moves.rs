use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn decommission_preserves_markers_and_moves_the_remote_object_reference() {
    let pools = in_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
    );
    let ctx = Ctx::background();
    write_moving_object(&pools, &ctx).await;
    let marker = write_marker(&pools, &ctx).await;
    let tiered = write_tiered_object(&pools, &ctx).await;
    let bucket = photos();
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();

    pools
        .decommission_pool(&ctx, 0, &pools.server_pools[0], &bucket)
        .await
        .unwrap();

    assert_marker_moved(&pools, &ctx, &marker).await;
    let options = crate::ObjectOptions {
        version_id: TIERED_ID.into(),
        ..Default::default()
    };
    let remote = pools.server_pools[1]
        .get_object_info(&ctx, MOVING_BUCKET, TIERED_OBJECT, options.clone())
        .await
        .unwrap();
    assert_eq!(remote.transitioned_object.name, tiered.transitioned_obj_name);
    assert_eq!(remote.transitioned_object.version_id, tiered.transition_version_id);
    let failure = pools.server_pools[0]
        .get_object_info(&ctx, MOVING_BUCKET, TIERED_OBJECT, options)
        .await
        .unwrap_err();
    assert!(crate::is_err_version_not_found(&failure), "{failure:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_destination_keeps_the_source_and_the_bucket_pending() {
    let pools = configured_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
        |pool, _, disk| {
            if pool == 1 {
                disk.object_write_failure = Some((MOVING_OBJECT.into(), StorageError::DiskFull));
            }
        },
    );
    let ctx = Ctx::background();
    let original = write_moving_object(&pools, &ctx).await;
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();
    pools.pool_meta.write().queue_buckets(0, &[photos()]);

    tokio::time::timeout(
        std::time::Duration::from_secs(4),
        pools.engine().restart_decommission(&ctx, 0),
    )
    .await
    .unwrap();
    let still_here = pools.server_pools[0]
        .get_object_info(&ctx, MOVING_BUCKET, MOVING_OBJECT, crate::ObjectOptions::default())
        .await
        .unwrap();
    assert_eq!(still_here.e_tag, original.e_tag);
    let metadata = pools.pool_meta.read();
    let state = metadata.pools[0].decommission.as_ref().unwrap();
    assert!(state.failed);
    assert_eq!(state.items_decommission_failed, 1);
    assert_eq!(metadata.pending_buckets(0).len(), 1);
    drop(metadata);
    assert!(pools.verify_decommission(&ctx, &ctx, 0).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_destination_that_cannot_write_a_tier_reference_leaves_it_in_the_source() {
    let pools = configured_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
        |pool, _, disk| {
            if pool == 1 {
                disk.object_write_failure = Some((TIERED_OBJECT.into(), StorageError::DiskFull));
            }
        },
    );
    let ctx = Ctx::background();
    let original = write_tiered_object(&pools, &ctx).await;
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();
    pools.pool_meta.write().queue_buckets(0, &[photos()]);

    assert!(pools.decommission_in_background(&ctx, 0).await.is_err());

    let options = crate::ObjectOptions {
        version_id: TIERED_ID.into(),
        ..Default::default()
    };
    let retained = pools.server_pools[0]
        .get_object_info(&ctx, MOVING_BUCKET, TIERED_OBJECT, options.clone())
        .await
        .unwrap();
    assert_eq!(retained.transitioned_object.name, original.transitioned_obj_name);
    let failure = pools.server_pools[1]
        .get_object_info(&ctx, MOVING_BUCKET, TIERED_OBJECT, options)
        .await
        .unwrap_err();
    assert!(crate::is_err_version_not_found(&failure), "{failure:#}");
    let meta = pools.pool_meta.read();
    assert_eq!(meta.pending_buckets(0).len(), 1);
    assert_eq!(
        meta.pools[0].decommission.as_ref().unwrap().items_decommission_failed,
        1
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_marker_copy_keeps_the_delete_marker_in_the_source() {
    let pools = configured_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
        |pool, _, disk| {
            if pool == 1 {
                disk.object_write_failure = Some((MOVING_OBJECT.into(), StorageError::DiskFull));
            }
        },
    );
    let ctx = Ctx::background();
    let marker = write_marker(&pools, &ctx).await;
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();
    pools.pool_meta.write().queue_buckets(0, &[photos()]);

    assert!(pools.decommission_in_background(&ctx, 0).await.is_err());

    let options = crate::ObjectOptions {
        version_id: marker.version_id,
        ..Default::default()
    };
    let (retained, _) = pools.server_pools[0]
        .get_object_info_full(&ctx, MOVING_BUCKET, MOVING_OBJECT, options.clone())
        .await;
    assert!(retained.delete_marker);
    let (missing, error) = pools.server_pools[1]
        .get_object_info_full(&ctx, MOVING_BUCKET, MOVING_OBJECT, options)
        .await;
    assert!(!missing.delete_marker);
    assert!(crate::is_err_version_not_found(&error.unwrap()));
    assert_eq!(pools.pool_meta.read().pending_buckets(0).len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_read_denial_during_copy_keeps_the_listed_source_version_pending() {
    let pools = configured_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
        |pool, _, disk| {
            if pool == 0 {
                disk.version_read_failure = Some((MOVING_OBJECT.into(), StorageError::DiskAccessDenied));
            }
        },
    );
    let ctx = Ctx::background();
    write_moving_object(&pools, &ctx).await;
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();
    pools.pool_meta.write().queue_buckets(0, &[photos()]);

    assert!(pools.decommission_in_background(&ctx, 0).await.is_err());

    let error = pools.server_pools[1]
        .get_object_info(&ctx, MOVING_BUCKET, MOVING_OBJECT, Default::default())
        .await
        .unwrap_err();
    assert!(crate::is_err_object_not_found(&error), "{error:#}");
    let meta = pools.pool_meta.read();
    assert_eq!(meta.pending_buckets(0).len(), 1);
    assert_eq!(
        meta.pools[0].decommission.as_ref().unwrap().items_decommission_failed,
        1
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unreadable_source_verification_keeps_the_bucket_resumable() {
    let volumes = [VolInfo {
        name: MOVING_BUCKET.into(),
        ..Default::default()
    }];
    let pools = configured_memory_pools(2, &volumes, |pool, index, disk| {
        if pool == 0 && index == 0 {
            disk.raw_read_failure = Some((MOVING_OBJECT.into(), StorageError::DiskAccessDenied));
        }
    });
    let ctx = Ctx::background();
    let original = write_moving_object(&pools, &ctx).await;
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();
    pools.pool_meta.write().queue_buckets(0, &[photos()]);

    let result = tokio::time::timeout(
        std::time::Duration::from_secs(4),
        pools.decommission_in_background(&ctx, 0),
    )
    .await
    .unwrap();
    let error = result.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::DiskAccessDenied), "{error:#}");
    assert_eq!(pools.pool_meta.read().pending_buckets(0).len(), 1);
    let destination = pools.server_pools[1]
        .get_object_info(&ctx, MOVING_BUCKET, MOVING_OBJECT, Default::default())
        .await
        .unwrap();
    assert_eq!(destination.e_tag, original.e_tag);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn decommission_retries_a_temporary_listing_error_without_retiring_the_bucket_early() {
    let volumes = [VolInfo {
        name: MOVING_BUCKET.into(),
        ..Default::default()
    }];
    let pools = configured_memory_pools(2, &volumes, |pool, _, disk| {
        if pool == 0 {
            disk.walk_failures.get_mut().push_back(StorageError::DiskAccessDenied);
        }
    });
    let ctx = Ctx::background();
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();
    pools.pool_meta.write().queue_buckets(0, &[photos()]);

    tokio::time::timeout(
        std::time::Duration::from_secs(6),
        pools.decommission_in_background(&ctx, 0),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(pools.pool_meta.read().is_bucket_decommissioned(0, MOVING_BUCKET));
}
