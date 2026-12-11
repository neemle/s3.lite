use super::*;

#[tokio::test]
async fn decommission_does_not_queue_work_when_its_metadata_volume_cannot_be_created() {
    let pools = configured_memory_pools(2, &[], |_, _, drive| {
        drive.volume_creation_failure = Some(StorageError::DiskFull);
    });
    let ctx = Ctx::background();

    let error = pools.start_decommission(&ctx, &[0]).await.unwrap_err();

    assert!(
        s3lite_errkit::find::<_, crate::StorageFull>(&error).is_some(),
        "{error:#}"
    );
    assert!(!pools.decommission_is_running());
    assert!(pools.pool_meta.read().pools[0].decommission.is_none());
}

#[tokio::test]
async fn persisted_decommission_failure_without_a_worker_leaves_no_running_pool() {
    let pools = in_memory_pools(2, &[]);
    let ctx = Ctx::background();
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();
    assert!(pools.decommission_is_running());

    pools.decommission_failed(&ctx, 0).await.unwrap();
    pools.reload_decommission_meta(&ctx).await.unwrap();

    assert!(!pools.decommission_is_running());
    assert!(pools.pool_meta.read().pools[0].decommission.as_ref().unwrap().failed);
}

#[tokio::test]
async fn cancellation_is_persisted_and_stops_the_decommission_worker() {
    let pools = in_memory_pools(2, &[]);
    let ctx = Ctx::background();
    let worker = ctx.child();
    pools.pool_meta.write().pools[0].decommission = Some(PoolDecommissionInfo {
        start_time: Timestamp::now(),
        ..Default::default()
    });
    pools.decommission_cancelers.lock()[0] = Some(worker.clone());

    pools.cancel_decommission(&ctx, 0).await.unwrap();
    assert!(worker.is_cancelled());
    assert!(!pools.decommission_is_running());
    pools.cancel_decommission(&ctx, 0).await.unwrap();
    pools.pool_meta.write().pools[0].decommission = None;
    pools.engine().reload_pool_meta(&ctx).await.unwrap();
    assert!(pools.pool_meta.read().pools[0].decommission.as_ref().unwrap().canceled);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_decommission_of_an_empty_pool_completes_and_persists_its_final_status() {
    let pools = in_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
    );
    let ctx = Ctx::background().child();
    pools.engine().decommission(&ctx, &[0]).await.unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        while !pools.pool_meta.read().pools[0].decommission.as_ref().unwrap().complete {
            tokio::task::yield_now().await;
        }
        loop {
            let mut persisted = crate::PoolMeta::default();
            persisted
                .load(&ctx, pools.server_pools[0].as_ref(), &pools.server_pools)
                .await
                .unwrap();
            if persisted.pools[0].decommission.as_ref().unwrap().complete {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("empty pool should decommission");
    ctx.cancel();
    assert!(pools.pool_meta.read().pending_buckets(0).is_empty());
    pools.complete_decommission(&Ctx::background(), 0).await.unwrap();
}

#[tokio::test]
async fn a_decommission_trace_names_the_version_and_reports_its_failure() {
    let pools = offline_pools(2);
    let ctx = Ctx::background().child();
    let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
    pools
        .deps
        .tele
        .trace
        .subscribe(crate::admin_types::TRACE_DECOMMISSION, sender, ctx.to_token(), None)
        .unwrap();
    let failure = anyhow::Error::new(StorageError::FaultyDisk);
    let paths = [
        "photos".into(),
        "image.jpg".into(),
        "26dcf5b5-2c44-4208-ac8e-f6814b427947".into(),
    ];
    DecomMetrics {}.log(&pools.deps, crate::DECOM_METRIC_DECOMMISSION_OBJECT, 0, &paths)(20, Some(&failure));

    let trace = receiver.try_recv().unwrap();
    assert!(trace.func_name.contains("(pool-id=0)"));
    assert_eq!(trace.path, paths.join(" "));
    assert_eq!(trace.bytes, 20);
    assert_eq!(trace.error, failure.to_string());
    ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn decommission_verifies_the_destination_before_retiring_the_source() {
    let pools = in_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
    );
    let ctx = Ctx::background();
    let bucket = photos();
    let original = write_moving_object(&pools, &ctx).await;
    set_lifecycle(&pools, MOVING_BUCKET, EXPIRE_ARCHIVE);
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();
    pools.pool_meta.write().queue_buckets(0, std::slice::from_ref(&bucket));

    tokio::time::timeout(
        std::time::Duration::from_secs(4),
        pools.decommission_in_background(&ctx, 0),
    )
    .await
    .unwrap()
    .unwrap();

    assert_object_moved(&pools, &original).await;
    assert!(pools.pool_meta.read().pending_buckets(0).is_empty());
    assert!(pools.pool_meta.read().is_bucket_decommissioned(0, MOVING_BUCKET));
    assert!(pools.decommission_bucket(&ctx, 0, &bucket).await.unwrap().is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_resumed_decommission_saves_the_key_after_the_checkpoint_interval() {
    let pools = in_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
    );
    let ctx = Ctx::background();
    write_moving_object(&pools, &ctx).await;
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    let previous = Timestamp::from_secs_nanos(1_700_000_000, 0);
    {
        let mut meta = pools.pool_meta.write();
        meta.decommission(0, space).unwrap();
        meta.pools[0].last_update = previous;
        meta.queue_buckets(0, &[photos()]);
    }

    assert_eq!(
        pools
            .decommission_pool_walk(&ctx, 0, &pools.server_pools[0], &photos())
            .await
            .unwrap(),
        1
    );

    let mut saved = crate::PoolMeta::default();
    saved
        .load(&ctx, pools.server_pools[0].as_ref(), &pools.server_pools)
        .await
        .unwrap();
    assert!(saved.pools[0].last_update > previous);
    assert_eq!(saved.pools[0].decommission.as_ref().unwrap().object, MOVING_OBJECT);
    assert_eq!(saved.pending_buckets(0).len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn decommission_leaves_a_bucket_queued_when_the_source_cannot_be_retired() {
    let pools = configured_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
        |pool, index, drive| {
            if pool == 0 {
                drive
                    .delete_failures
                    .get_mut()
                    .push_back(StorageError::DiskAccessDenied);
                if index == 0 {
                    drive.raw_read_failure = Some((MOVING_OBJECT.into(), StorageError::DiskAccessDenied));
                }
            }
        },
    );
    let ctx = Ctx::background();
    let original = write_moving_object(&pools, &ctx).await;
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();
    pools.pool_meta.write().queue_buckets(0, &[photos()]);

    let error = pools.decommission_in_background(&ctx, 0).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::DiskAccessDenied), "{error:#}");

    for pool in &pools.server_pools {
        let options = crate::ObjectOptions {
            version_id: crate::migration_version_key(&original.version_id),
            ..Default::default()
        };
        let info = pool
            .get_object_info(&ctx, MOVING_BUCKET, MOVING_OBJECT, options)
            .await
            .unwrap();
        assert_eq!(info.e_tag, original.e_tag);
    }
    assert_eq!(pools.pool_meta.read().pending_buckets(0).len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn decommission_removes_a_stale_copy_without_overwriting_the_newer_destination() {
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
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();

    pools
        .decommission_pool(&ctx, 0, &pools.server_pools[0], &photos())
        .await
        .unwrap();

    assert_object_moved(&pools, &winner).await;
}
