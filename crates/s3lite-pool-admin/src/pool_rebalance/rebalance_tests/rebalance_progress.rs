use super::*;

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
