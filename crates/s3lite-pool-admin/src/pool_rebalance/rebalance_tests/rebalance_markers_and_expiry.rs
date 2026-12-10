use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rebalance_leaves_a_marker_when_the_destination_cannot_write_it() {
    let pools = configured_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
        |pool, _, disk| {
            if pool == 1 {
                disk.object_write_failure = Some((MOVING_OBJECT.into(), crate::StorageError::DiskFull));
            }
        },
    );
    let ctx = Ctx::background();
    let marker = write_marker(&pools, &ctx).await;
    set_participating_pool(&pools);

    pools.rebalance_bucket(&ctx, MOVING_BUCKET, 0).await.unwrap();

    let options = crate::ObjectOptions {
        version_id: marker.version_id,
        ..Default::default()
    };
    let (source, _) = pools.server_pools[0]
        .get_object_info_full(&ctx, MOVING_BUCKET, MOVING_OBJECT, options.clone())
        .await;
    assert!(source.delete_marker);
    let (target, error) = pools.server_pools[1]
        .get_object_info_full(&ctx, MOVING_BUCKET, MOVING_OBJECT, options)
        .await;
    assert!(!target.delete_marker);
    assert!(crate::is_err_version_not_found(&error.unwrap()));
    let state = pools.rebal_meta.read();
    assert_eq!(state.as_ref().unwrap().pool_stats[0].as_ref().unwrap().num_versions, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rebalance_does_not_count_a_version_it_could_not_read() {
    let pools = configured_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
        |pool, _, disk| {
            if pool == 0 {
                disk.version_read_failure = Some((MOVING_OBJECT.into(), crate::StorageError::DiskAccessDenied));
            }
        },
    );
    let ctx = Ctx::background();
    write_moving_object(&pools, &ctx).await;
    set_participating_pool(&pools);

    pools.rebalance_bucket(&ctx, MOVING_BUCKET, 0).await.unwrap();

    let error = pools.server_pools[1]
        .get_object_info(&ctx, MOVING_BUCKET, MOVING_OBJECT, Default::default())
        .await
        .unwrap_err();
    assert!(crate::is_err_object_not_found(&error), "{error:#}");
    let state = pools.rebal_meta.read();
    let stats = state.as_ref().unwrap().pool_stats[0].as_ref().unwrap();
    assert_eq!((stats.num_versions, stats.bytes), (0, 0));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rebalance_does_not_copy_an_object_whose_expiration_still_applies() {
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
    set_participating_pool(&pools);

    tokio::time::timeout(
        std::time::Duration::from_secs(3),
        pools.rebalance_bucket(&ctx, MOVING_BUCKET, 0),
    )
    .await
    .unwrap()
    .unwrap();

    assert_expired_from_pools(&pools, &ctx).await;
    assert_eq!(events.0.lock()[0].object.name, MOVING_OBJECT);
    let state = pools.rebal_meta.read();
    let stats = state.as_ref().unwrap().pool_stats[0].as_ref().unwrap();
    assert_eq!((stats.num_versions, stats.bytes), (0, 0));
}

#[tokio::test]
async fn expiry_of_a_restored_copy_is_not_a_rebalance_deletion() {
    let pools = in_memory_pools(
        2,
        &[VolInfo { name: MOVING_BUCKET.into(), ..Default::default() }],
    );
    let ctx = Ctx::background();
    let lifecycle = EXPIRE_ARCHIVE.replace("<Prefix>archive/</Prefix>", "<Prefix>ordinary/</Prefix>");
    set_lifecycle(&pools, MOVING_BUCKET, &lifecycle);
    let events = record_notifications(&pools);
    let restored = crate::pool_admin_test_support::write_expired_restore(&pools, &ctx).await;
    let walk = RebalanceWalk {
        policy: crate::BucketPolicy::load(&pools, &ctx, MOVING_BUCKET).await.unwrap(),
        pools: pools.clone(),
        ctx: ctx.clone(),
        pool_idx: 0,
        bucket: MOVING_BUCKET.into(),
        workers: crate::pkg::workers::sized(1),
    };

    // The restore deadline can pass while the lifecycle check awaits the tier history.
    let history = tokio::sync::Mutex::new(crate::MigrationHistory::default());
    let action = walk.lifecycle_action(&restored, &history).await;
    assert_eq!(action, crate::internal::bucket::lifecycle::NONE_ACTION);
    assert!(events.0.lock().is_empty());

    let options = crate::ObjectOptions { version_id: restored.version_id, ..Default::default() };
    let retained = pools.server_pools[0]
        .get_object_info(&ctx, MOVING_BUCKET, TIERED_OBJECT, options)
        .await
        .unwrap();
    assert_eq!(retained.transitioned_object.version_id, restored.transition_version_id);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rebalance_keeps_data_that_current_versioned_expiry_would_only_hide() {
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
    set_participating_pool(&pools);

    tokio::time::timeout(
        std::time::Duration::from_secs(3),
        pools.rebalance_bucket(&ctx, MOVING_BUCKET, 0),
    )
    .await
    .unwrap()
    .unwrap();

    assert_object_moved(&pools, &original).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rebalance_keeps_an_expired_key_when_another_pool_owns_a_tiered_revision() {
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
    set_participating_pool(&pools);

    pools.rebalance_bucket(&ctx, MOVING_BUCKET, 0).await.unwrap();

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
