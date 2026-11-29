use super::*;
use crate::{
    PoolOpError, REBAL_COMPLETED, REBAL_FAILED, REBAL_STARTED, REBAL_STOPPED, RebalanceMeta, RebalanceStats,
    pool_admin_test_support::{
        EXPIRE_ALL_ARCHIVE_VERSIONS, EXPIRE_ARCHIVE, MOVING_BUCKET, MOVING_OBJECT, TIERED_ID, TIERED_OBJECT,
        assert_expired_from_pools, assert_marker_moved, assert_object_moved, configured_memory_pools,
        enable_versioning, in_memory_pools, listing_of_removed_version, offline_pools, record_notifications,
        remove_versions_after_listing, set_lifecycle, write_damaged_archive_metadata, write_marker,
        write_moving_object, write_moving_object_at, write_moving_revision, write_tiered_object, write_tiered_revision,
    },
};
use s3lite_ctx::{Ctx, CtxError};
use s3lite_time::Timestamp;
use s3lite_types::cmd::VolInfo;
use std::sync::Arc;

struct LoadingBucketVersioning;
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

fn set_participating_pool(pools: &crate::ErasureServerPools) {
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

#[tokio::test]
async fn a_cancelled_rebalance_save_leaves_the_on_disk_state_untouched() {
    let ctx = Ctx::background();
    let pools = in_memory_pools(2, &[]);
    pools.init_rebalance_meta(&ctx, &[]).await.unwrap();
    let canceled = ctx.child();
    canceled.cancel();
    assert!(
        pools
            .persist_rebalance_stats(&canceled, 0, REBAL_SAVE_STOPPED_AT)
            .await
            .is_err()
    );

    pools.load_rebalance_meta(&ctx).await.unwrap();
    assert!(pools.rebal_meta.read().as_ref().unwrap().stopped_at.is_zero());
}

#[tokio::test(start_paused = true)]
async fn rebalance_records_progress_during_the_run_and_marks_completion_after_the_worker_exits() {
    let pools = in_memory_pools(2, &[]);
    let ctx = Ctx::background();
    let signed = pools.init_rebalance_meta(&ctx, &[]).await.unwrap();
    {
        let mut state = pools.rebal_meta.write();
        let source = state.as_mut().unwrap().pool_stats[0].as_mut().unwrap();
        source.participating = true;
        source.info.status = REBAL_STARTED;
        source.bytes = 64;
    }
    let (done, receiver) = tokio::sync::mpsc::channel(1);
    let writer = tokio::spawn(pools.clone().save_stats_until_done(0, receiver));
    tokio::task::yield_now().await;
    tokio::time::advance(std::time::Duration::from_secs(11)).await;
    tokio::task::yield_now().await;
    let mut on_disk = RebalanceMeta::default();
    on_disk.load(&ctx, pools.server_pools[0].as_ref()).await.unwrap();
    assert_eq!(on_disk.id, signed);
    assert_eq!(on_disk.pool_stats[0].as_ref().unwrap().bytes, 64);
    assert_eq!(on_disk.pool_stats[0].as_ref().unwrap().info.status, REBAL_STARTED);

    drop(done);
    writer.await.unwrap();
    on_disk.load(&ctx, pools.server_pools[0].as_ref()).await.unwrap();
    assert_eq!(on_disk.pool_stats[0].as_ref().unwrap().info.status, REBAL_COMPLETED);
}

#[tokio::test(start_paused = true)]
async fn starting_a_rebalance_runs_the_local_participating_pool() {
    let pools = in_memory_pools(2, &[]);
    let ctx = Ctx::background();
    pools.init_rebalance_meta(&ctx, &[]).await.unwrap();
    {
        let mut state = pools.rebal_meta.write();
        let source = state.as_mut().unwrap().pool_stats[0].as_mut().unwrap();
        source.participating = true;
        source.info.status = REBAL_STARTED;
    }
    pools.start_rebalancing();
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        loop {
            let mut stored = RebalanceMeta::default();
            stored.load(&ctx, pools.server_pools[0].as_ref()).await.unwrap();
            if stored.pool_stats[0].as_ref().unwrap().info.status == REBAL_COMPLETED {
                assert!(!stored.pool_stats[1].as_ref().unwrap().participating);
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    pools.stop_rebalancing().unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_node_does_not_run_the_rebalance_of_a_pool_led_by_a_peer() {
    let pools = in_memory_pools(2, &[]);
    let ctx = Ctx::background();
    pools.init_rebalance_meta(&ctx, &[]).await.unwrap();
    {
        let mut state = pools.rebal_meta.write();
        let source = state.as_mut().unwrap().pool_stats[0].as_mut().unwrap();
        source.participating = true;
        source.info.status = REBAL_STARTED;
    }
    let mut topology = pools.deps.app.cells.rt.endpoints.write();
    let mut peer = crate::new_endpoint("http://storage-peer.example:9000/data/disk-0").unwrap();
    peer.pool_idx = 0;
    peer.set_idx = 0;
    peer.disk_idx = 0;
    assert!(!peer.is_local);
    topology.0[0].endpoints.0[0] = peer;
    drop(topology);

    pools.start_rebalancing();
    tokio::time::advance(std::time::Duration::from_secs(12)).await;
    tokio::task::yield_now().await;
    let state = pools.rebal_meta.read();
    assert_eq!(
        state.as_ref().unwrap().pool_stats[0].as_ref().unwrap().info.status,
        REBAL_STARTED
    );
    drop(state);
    pools.stop_rebalancing().unwrap();
}

#[tokio::test]
async fn rebalance_preserves_persisted_stats_when_the_local_state_is_not_loaded() {
    let pools = in_memory_pools(2, &[]);
    let ctx = Ctx::background();
    let id = pools.init_rebalance_meta(&ctx, &["photos".into()]).await.unwrap();
    *pools.rebal_meta.write() = None;

    pools.persist_rebalance_stats(&ctx, 0, REBAL_SAVE_STATS).await.unwrap();

    let mut persisted = RebalanceMeta::default();
    persisted.load(&ctx, pools.server_pools[0].as_ref()).await.unwrap();
    assert_eq!(persisted.id, id);
    assert_eq!(persisted.pool_stats.len(), 2);
    assert!(persisted.stopped_at.is_zero());
}

#[tokio::test]
async fn an_unrecognized_rebalance_save_option_preserves_the_persisted_checkpoint() {
    let pools = in_memory_pools(2, &[]);
    let ctx = Ctx::background();
    let store = pools.server_pools[0].as_ref();
    let id = pools.init_rebalance_meta(&ctx, &["photos".into()]).await.unwrap();
    let mut baseline = RebalanceMeta::default();
    baseline.load(&ctx, store).await.unwrap();
    let written_bytes = baseline.pool_stats[0].as_ref().unwrap().bytes;
    pools.rebal_meta.write().as_mut().unwrap().pool_stats[0].as_mut().unwrap().bytes = written_bytes + 128;

    pools.persist_rebalance_stats(&ctx, 0, crate::RebalSaveOpts(2)).await.unwrap();

    let mut persisted = RebalanceMeta::default();
    persisted.load(&ctx, store).await.unwrap();
    assert_eq!(persisted.id, id);
    assert_eq!(persisted.stopped_at, baseline.stopped_at);
    assert_eq!(persisted.pool_stats[0].as_ref().unwrap().bytes, written_bytes);
    let reloaded = pools.rebal_meta.read();
    assert_eq!(reloaded.as_ref().unwrap().pool_stats[0].as_ref().unwrap().bytes, written_bytes);
}

#[tokio::test]
async fn a_checkpoint_missing_on_disk_is_recreated_from_the_running_rebalance() {
    let ctx = Ctx::background();
    let pools = in_memory_pools(2, &[]);
    set_participating_pool(&pools);
    pools.rebal_meta.write().as_mut().unwrap().id = "3d71fa0e-6a4e-440a-aeaa-a719b390986a".into();

    pools.persist_rebalance_stats(&ctx, 0, REBAL_SAVE_STATS).await.unwrap();

    let mut stored = RebalanceMeta::default();
    stored.load(&ctx, pools.server_pools[0].as_ref()).await.unwrap();
    assert_eq!(stored.id, "3d71fa0e-6a4e-440a-aeaa-a719b390986a");
    assert_eq!(stored.pool_stats[0].as_ref().unwrap().info.status, REBAL_STARTED);
}

#[tokio::test]
async fn a_corrupt_rebalance_checkpoint_is_refused_without_overwriting_it() {
    use crate::{ObjectOptions, REBAL_META_NAME, read_config_with_metadata, save_config};

    let ctx = Ctx::background();
    let pools = in_memory_pools(2, &[]);
    set_participating_pool(&pools);
    let store = pools.server_pools[0].as_ref();
    let corrupt_checkpoint = b"invalid rebalance encoding";
    save_config(&ctx, store, REBAL_META_NAME, corrupt_checkpoint)
        .await
        .unwrap();

    let error = pools
        .persist_rebalance_stats(&ctx, 0, REBAL_SAVE_STOPPED_AT)
        .await
        .unwrap_err();

    assert!(error.to_string().contains("unknown format"), "{error:#}");
    pools.save_stats_once(0, "final checkpoint", true).await;
    let (raw, _) = read_config_with_metadata(&ctx, store, REBAL_META_NAME, ObjectOptions::default())
        .await
        .unwrap();
    assert_eq!(raw, corrupt_checkpoint);
    assert!(pools.rebal_meta.read().as_ref().unwrap().stopped_at.is_zero());
}

#[tokio::test]
async fn a_persisted_rebalance_without_participating_pools_is_idle() {
    let ctx = Ctx::background();
    let pools = in_memory_pools(2, &[]);
    pools.init_rebalance_meta(&ctx, &[]).await.unwrap();
    {
        let mut meta = pools.rebal_meta.write();
        for stats in meta.as_mut().unwrap().pool_stats.iter_mut().flatten() {
            stats.participating = false;
        }
    }
    pools.persist_rebalance_stats(&ctx, 0, REBAL_SAVE_STATS).await.unwrap();
    pools.persist_rebalance_stats(&ctx, 1, REBAL_SAVE_STATS).await.unwrap();
    assert!(!pools.engine().is_rebalance_started(&ctx).await);
}

#[tokio::test]
async fn cancelled_rebalance_reports_the_error_and_persists_its_final_status() {
    let ctx = Ctx::background().child();
    let pools = in_memory_pools(2, &[]);
    let id = pools.init_rebalance_meta(&ctx, &["photos".into()]).await.unwrap();
    {
        let mut meta = pools.rebal_meta.write();
        let source = meta.as_mut().unwrap().pool_stats[0].as_mut().unwrap();
        source.participating = true;
        source.info.status = REBAL_STARTED;
    }
    ctx.cancel();

    let error = pools.rebalance_buckets(&ctx, 0).await.unwrap_err();
    assert!(s3lite_ctx::is_canceled(&error));

    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        let mut stored = RebalanceMeta::default();
        loop {
            stored
                .load(&Ctx::background(), pools.server_pools[0].as_ref())
                .await
                .unwrap();
            let stats = stored.pool_stats[0].as_ref().unwrap();
            if stats.info.status == REBAL_STOPPED {
                assert_eq!(stored.id, id);
                assert_eq!(stats.buckets, ["photos"]);
                assert!(!stats.info.end_time.is_zero());
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the worker should persist the cancellation");
}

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
