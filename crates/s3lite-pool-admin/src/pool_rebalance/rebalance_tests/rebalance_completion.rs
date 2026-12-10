use super::*;

pub(super) struct LoadingBucketVersioning;
s3lite_service_core::impl_hub_any!(LoadingBucketVersioning);

#[async_trait::async_trait]
impl crate::BucketVersioningQueries for LoadingBucketVersioning {
    async fn enabled(&self, _: &str) -> bool {
        panic!("lookup the bucket config instead")
    }
    async fn prefix_enabled(&self, _: &str, _: &str) -> bool {
        panic!("lookup the bucket config instead")
    }
    async fn suspended(&self, _: &str) -> bool {
        panic!("lookup the bucket config instead")
    }
    async fn prefix_suspended(&self, _: &str, _: &str) -> bool {
        panic!("lookup the bucket config instead")
    }
    async fn get_value(&self, _: &str) -> anyhow::Result<crate::internal::bucket::versioning::Versioning> {
        Err(crate::BucketMetadataError::BucketMetadataNotInitialized.into())
    }
}

fn started_pools() -> Arc<crate::ErasureServerPools> {
    let pools = offline_pools(2);
    set_participating_pool(&pools);
    pools
}

pub(super) fn set_participating_pool(pools: &crate::ErasureServerPools) {
    let mut source = RebalanceStats {
        participating: true,
        init_free_space: 256,
        init_capacity: 1024,
        ..Default::default()
    };
    source.info.status = REBAL_STARTED;
    *pools.rebal_meta.write() = Some(RebalanceMeta {
        percent_free_goal: 0.5,
        pool_stats: vec![Some(source), Some(RebalanceStats::default())],
        ..Default::default()
    });
}

#[test]
fn a_pool_completes_when_moved_bytes_reach_the_free_space_goal() {
    let pools = started_pools();
    assert_eq!(pools.participating_pools(), [0]);
    assert!(!pools.check_if_rebalance_done(0));

    pools.rebal_meta.write().as_mut().unwrap().pool_stats[0]
        .as_mut()
        .unwrap()
        .bytes = 224;
    assert!(pools.check_if_rebalance_done(0));
    let status = pools.rebal_meta.read().as_ref().unwrap().pool_stats[0]
        .as_ref()
        .unwrap()
        .info
        .clone();
    assert_eq!(status.status, REBAL_COMPLETED);
    assert!(!status.end_time.is_zero());
    assert!(pools.check_if_rebalance_done(0));
    assert!(pools.participating_pools().is_empty());
}

#[tokio::test]
async fn rebalance_distinguishes_success_cancellation_and_storage_failure() {
    let pools = started_pools();
    let read_error = crate::StorageError::FaultyDisk;
    let outcomes = [
        (None, REBAL_COMPLETED, "completed at "),
        (Some(CtxError::Canceled.into()), REBAL_STOPPED, "stopped at "),
        (Some(read_error.into()), REBAL_FAILED, "stopped at "),
    ];
    for (error, expected, message) in outcomes {
        let trace = pools.record_rebalance_end(0, error).await;
        assert!(trace.starts_with(message));
        let state = pools.rebal_meta.read();
        let info = &state.as_ref().unwrap().pool_stats[0].as_ref().unwrap().info;
        assert_eq!(info.status, expected);
        assert!(!info.end_time.is_zero());
        assert_eq!(trace.contains(&read_error.to_string()), expected == REBAL_FAILED);
    }
}

#[tokio::test]
async fn canceling_a_rebalance_leaves_its_current_bucket_pending() {
    let pools = started_pools();
    let ctx = Ctx::background().child();
    ctx.cancel();
    pools.rebal_meta.write().as_mut().unwrap().pool_stats[0]
        .as_mut()
        .unwrap()
        .buckets = vec!["photos".into()];

    let error = pools.rebalance_pending_buckets(&ctx, 0).await.unwrap_err();
    assert!(s3lite_ctx::is_canceled(&error.error()));
    assert_eq!(pools.next_rebal_bucket(0), ("photos".into(), true));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancellation_during_a_rebalance_listing_keeps_the_bucket_pending() {
    let started = Arc::new(tokio::sync::Notify::new());
    let resume = Arc::new(tokio::sync::Notify::new());
    let pools = configured_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
        |pool, index, disk| {
            if pool == 0 && index == 0 {
                disk.listing_wait = Some((started.clone(), resume.clone()));
            }
        },
    );
    let ctx = Ctx::background().child();
    set_participating_pool(&pools);
    pools.rebal_meta.write().as_mut().unwrap().pool_stats[0]
        .as_mut()
        .unwrap()
        .buckets = vec![MOVING_BUCKET.into()];
    let cancel_listing = async {
        started.notified().await;
        ctx.cancel();
        resume.notify_one();
    };

    let (result, ()) = tokio::time::timeout(std::time::Duration::from_secs(3), async {
        tokio::join!(pools.rebalance_next_bucket(&ctx, MOVING_BUCKET, 0), cancel_listing)
    })
    .await
    .unwrap();
    assert!(s3lite_ctx::is_canceled(&result.unwrap_err().error()));
    assert_eq!(pools.next_rebal_bucket(0), (MOVING_BUCKET.into(), true));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_concurrently_removed_version_is_neither_restored_nor_counted() {
    let pools = configured_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
        |pool, index, drive| {
            if pool == 0 {
                *drive.initial_walk_entries.get_mut() = Some(listing_of_removed_version(index));
            }
        },
    );
    let ctx = Ctx::background();
    set_participating_pool(&pools);

    pools.rebalance_bucket(&ctx, MOVING_BUCKET, 0).await.unwrap();

    assert_expired_from_pools(&pools, &ctx).await;
    let meta = pools.rebal_meta.read();
    let stats = meta.as_ref().unwrap().pool_stats[0].as_ref().unwrap();
    assert_eq!((stats.num_versions, stats.bytes), (0, 0));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rebalance_does_not_resurrect_a_version_removed_after_its_reader_opened() {
    let pools = configured_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
        |pool, index, drive| {
            if pool == 0 {
                remove_versions_after_listing(index, drive);
            }
        },
    );
    let ctx = Ctx::background();
    set_participating_pool(&pools);

    pools.rebalance_bucket(&ctx, MOVING_BUCKET, 0).await.unwrap();

    assert_expired_from_pools(&pools, &ctx).await;
    let meta = pools.rebal_meta.read();
    let stats = meta.as_ref().unwrap().pool_stats[0].as_ref().unwrap();
    assert_eq!((stats.num_versions, stats.bytes), (0, 0));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rebalance_does_not_copy_or_count_a_key_with_an_undecodable_version() {
    let pools = in_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
    );
    let ctx = Ctx::background();
    write_damaged_archive_metadata(&pools, &ctx).await;
    set_participating_pool(&pools);

    pools.rebalance_bucket(&ctx, MOVING_BUCKET, 0).await.unwrap();

    let failure = pools.server_pools[1]
        .get_object_info(&ctx, MOVING_BUCKET, MOVING_OBJECT, Default::default())
        .await
        .unwrap_err();
    assert!(crate::is_err_object_not_found(&failure));
    let state = pools.rebal_meta.read();
    let stats = state.as_ref().unwrap().pool_stats[0].as_ref().unwrap();
    assert_eq!((stats.num_versions, stats.bytes), (0, 0));
}

#[tokio::test]
async fn completing_an_empty_rebalance_does_not_create_pending_work() {
    let pools = started_pools();
    let ctx = Ctx::background().child();
    pools.rebalance_pending_buckets(&ctx, 0).await.unwrap();
    assert_eq!(pools.next_rebal_bucket(0), (String::new(), false));

    ctx.cancel();
    let error = pools.rebalance_pending_buckets(&ctx, 0).await.unwrap_err();
    assert!(s3lite_ctx::is_canceled(&error.error()));
}

#[tokio::test]
async fn stopping_an_uninitialized_rebalance_reports_that_it_does_not_exist() {
    let pools = in_memory_pools(2, &[]);
    let ctx = Ctx::background();
    let error = pools
        .persist_rebalance_stats(&ctx, 0, REBAL_SAVE_STOPPED_AT)
        .await
        .unwrap_err();
    assert!(
        s3lite_errkit::has(&error, &PoolOpError::RebalanceNotStarted),
        "{error:#}"
    );
    assert!(pools.rebal_meta.read().is_none());
}

#[tokio::test]
async fn stopping_a_rebalance_persists_its_status_for_a_reload() {
    let pools = in_memory_pools(2, &[]);
    let ctx = Ctx::background();
    let signed = pools
        .engine()
        .init_rebalance_meta(&ctx, &["photos".into()])
        .await
        .unwrap();
    assert!(!signed.is_empty());

    pools
        .engine()
        .save_rebalance_stats(&ctx, 0, REBAL_SAVE_STOPPED_AT)
        .await
        .unwrap();
    *pools.rebal_meta.write() = None;
    pools.engine().load_rebalance_meta(&ctx).await.unwrap();
    let state = pools.rebal_meta.read();
    assert_eq!(state.as_ref().unwrap().id, signed);
    assert!(!state.as_ref().unwrap().stopped_at.is_zero());
    assert!(state.as_ref().unwrap().pool_stats.iter().all(Option::is_some));
}
