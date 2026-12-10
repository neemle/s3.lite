use super::*;

#[tokio::test]
async fn a_rebalance_keeps_the_bucket_pending_until_startup_finishes() {
    let pools = in_memory_pools(2, &[]);
    let ctx = Ctx::background();
    set_participating_pool(&pools);
    pools.rebal_meta.write().as_mut().unwrap().pool_stats[0]
        .as_mut()
        .unwrap()
        .buckets = vec!["photos".into()];
    pools.deps.infra.objects.svc_set(None);
    let error = pools.rebalance_bucket(&ctx, "photos", 0).await.unwrap_err();
    assert!(
        s3lite_errkit::has(&error, &crate::PeerError::ServerNotInitialized),
        "{error:#}"
    );
    pools
        .rebalance_next_bucket(&ctx, "photos", 0)
        .await
        .map_err(|failure| failure.error())
        .unwrap();
    assert_eq!(pools.next_rebal_bucket(0), ("photos".into(), true));

    pools.deps.infra.objects.svc_set(Some(pools.clone()));
    pools
        .deps
        .buckets
        .bucket_versioning_sys
        .svc_set(Some(Arc::new(LoadingBucketVersioning)));
    let error = pools.rebalance_bucket(&ctx, "photos", 0).await.unwrap_err();
    assert!(
        s3lite_errkit::has(&error, &crate::BucketMetadataError::BucketMetadataNotInitialized),
        "{error:#}"
    );
    pools
        .rebalance_next_bucket(&ctx, "photos", 0)
        .await
        .map_err(|failure| failure.error())
        .unwrap();
    assert_eq!(pools.next_rebal_bucket(0), ("photos".into(), true));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rebalance_copies_bytes_and_retires_its_source_version_and_bucket() {
    let pools = in_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
    );
    let ctx = Ctx::background();
    let original = write_moving_object(&pools, &ctx).await;
    set_lifecycle(&pools, MOVING_BUCKET, EXPIRE_ARCHIVE);
    set_participating_pool(&pools);
    pools.rebal_meta.write().as_mut().unwrap().pool_stats[0]
        .as_mut()
        .unwrap()
        .buckets = vec![MOVING_BUCKET.into()];

    tokio::time::timeout(
        std::time::Duration::from_secs(4),
        pools.rebalance_pending_buckets(&ctx, 0),
    )
    .await
    .unwrap()
    .map_err(|err| err.error())
    .unwrap();

    assert_object_moved(&pools, &original).await;
    let state = pools.rebal_meta.read();
    let stats = state.as_ref().unwrap().pool_stats[0].as_ref().unwrap();
    assert_eq!(stats.rebalanced_buckets, [MOVING_BUCKET]);
    assert_eq!(stats.num_versions, 1);
    assert!(stats.bytes > 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn inability_to_list_a_set_leaves_its_objects_and_rebalance_counters_untouched() {
    let pools = configured_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
        |pool, _, drive| {
            if pool == 0 {
                drive
                    .walk_failures
                    .get_mut()
                    .push_back(crate::StorageError::DiskAccessDenied);
            }
        },
    );
    let ctx = Ctx::background();
    let original = write_moving_object(&pools, &ctx).await;
    set_participating_pool(&pools);

    pools.rebalance_bucket(&ctx, MOVING_BUCKET, 0).await.unwrap();

    let source = pools.server_pools[0]
        .get_object_info(&ctx, MOVING_BUCKET, MOVING_OBJECT, Default::default())
        .await
        .unwrap();
    assert_eq!(source.e_tag, original.e_tag);
    let error = pools.server_pools[1]
        .get_object_info(&ctx, MOVING_BUCKET, MOVING_OBJECT, Default::default())
        .await
        .unwrap_err();
    assert!(crate::is_err_object_not_found(&error));
    let state = pools.rebal_meta.read();
    let stats = state.as_ref().unwrap().pool_stats[0].as_ref().unwrap();
    assert_eq!((stats.num_versions, stats.bytes), (0, 0));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rebalance_retires_a_stale_source_without_replacing_the_newer_destination() {
    let pools = in_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
    );
    let ctx = Ctx::background();
    let stale = write_moving_object_at(&pools, &ctx, Timestamp::from_secs_nanos(1_700_000_000, 0)).await;
    let winner = write_moving_revision(&pools, &ctx, 1, Timestamp::from_secs_nanos(1_700_000_001, 0)).await;
    assert_eq!(winner.version_id, stale.version_id);
    set_participating_pool(&pools);

    pools.rebalance_bucket(&ctx, MOVING_BUCKET, 0).await.unwrap();

    assert_object_moved(&pools, &winner).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn successful_copy_survives_a_source_retirement_error() {
    let pools = configured_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
        |pool, _, drive| {
            if pool == 0 {
                drive
                    .delete_failures
                    .get_mut()
                    .push_back(crate::StorageError::DiskAccessDenied);
            }
        },
    );
    let ctx = Ctx::background();
    let original = write_moving_object(&pools, &ctx).await;
    set_participating_pool(&pools);

    pools.rebalance_bucket(&ctx, MOVING_BUCKET, 0).await.unwrap();

    for pool in &pools.server_pools {
        let info = pool
            .get_object_info(&ctx, MOVING_BUCKET, MOVING_OBJECT, Default::default())
            .await
            .unwrap();
        assert_eq!(info.e_tag, original.e_tag);
        assert_eq!(info.mod_time, original.mod_time);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_listing_already_in_flight_stops_moving_objects_when_rebalance_reaches_its_goal() {
    let pools = in_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
    );
    let ctx = Ctx::background();
    let original = write_moving_object(&pools, &ctx).await;
    set_participating_pool(&pools);
    pools.rebal_meta.write().as_mut().unwrap().pool_stats[0]
        .as_mut()
        .unwrap()
        .bytes = 256;

    pools.rebalance_bucket(&ctx, MOVING_BUCKET, 0).await.unwrap();

    let source = pools.server_pools[0]
        .get_object_info(&ctx, MOVING_BUCKET, MOVING_OBJECT, Default::default())
        .await
        .unwrap();
    assert_eq!(source.e_tag, original.e_tag);
    let error = pools.server_pools[1]
        .get_object_info(&ctx, MOVING_BUCKET, MOVING_OBJECT, Default::default())
        .await
        .unwrap_err();
    assert!(crate::is_err_object_not_found(&error));
    let state = pools.rebal_meta.read();
    let stats = state.as_ref().unwrap().pool_stats[0].as_ref().unwrap();
    assert_eq!(stats.info.status, REBAL_COMPLETED);
    assert_eq!(stats.num_versions, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rebalance_preserves_delete_markers_and_leaves_remote_payloads_in_place() {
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
    set_participating_pool(&pools);

    pools.rebalance_bucket(&ctx, MOVING_BUCKET, 0).await.unwrap();

    assert_marker_moved(&pools, &ctx, &marker).await;
    let options = crate::ObjectOptions {
        version_id: TIERED_ID.into(),
        ..Default::default()
    };
    let remote = pools.server_pools[0]
        .get_object_info(&ctx, MOVING_BUCKET, TIERED_OBJECT, options.clone())
        .await
        .unwrap();
    assert_eq!(remote.transitioned_object.name, tiered.transitioned_obj_name);
    let missing = pools.server_pools[1]
        .get_object_info(&ctx, MOVING_BUCKET, TIERED_OBJECT, options)
        .await
        .unwrap_err();
    assert!(crate::is_err_version_not_found(&missing), "{missing:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rebalance_does_not_retire_or_count_an_object_it_could_not_write() {
    let volumes = [VolInfo {
        name: MOVING_BUCKET.into(),
        ..Default::default()
    }];
    let pools = configured_memory_pools(2, &volumes, |pool, _, disk| {
        if pool == 1 {
            disk.object_write_failure = Some((MOVING_OBJECT.into(), crate::StorageError::DiskFull));
        }
    });
    let ctx = Ctx::background();
    let original = write_moving_object(&pools, &ctx).await;
    set_participating_pool(&pools);
    tokio::time::timeout(
        std::time::Duration::from_secs(4),
        pools.rebalance_bucket(&ctx, MOVING_BUCKET, 0),
    )
    .await
    .unwrap()
    .unwrap();

    let source = pools.server_pools[0]
        .get_object_info(&ctx, MOVING_BUCKET, MOVING_OBJECT, crate::ObjectOptions::default())
        .await
        .unwrap();
    assert_eq!(source.e_tag, original.e_tag);
    let metadata = pools.rebal_meta.read();
    let stats = metadata.as_ref().unwrap().pool_stats[0].as_ref().unwrap();
    assert_eq!((stats.num_versions, stats.bytes), (0, 0));
}
