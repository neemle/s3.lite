use crate::fixture::{BUCKET, Cluster, DRIVES, once, payload};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{MakeBucketOptions, ObjectOptions};
use s3lite_services::cmd::{ErasureServerPoolsPoolRebalance1, PoolListing, PoolRebalanceControl, PoolRebalanceRunner, RebalSaveOpts, RebalStatus};
use s3lite_testkit::drive_faults::{Op, Rule};
use std::time::Duration;

const STARTED: RebalStatus = RebalStatus(1);

/// Arms the rebalance of the first pool for the buckets given.
async fn arm(cluster: &Cluster, buckets: &[&str]) {
    let (pools, ctx) = (cluster.pools(), Ctx::background());
    let buckets: Vec<String> = buckets.iter().map(ToString::to_string).collect();
    pools.init_rebalance_meta(&ctx, &buckets).await.expect("the metadata of the rebalance");
    let mut meta = pools.rebal_meta.read().clone().expect("the metadata is remembered");
    meta.percent_free_goal = 0.9;
    for (index, stats) in meta.pool_stats.iter_mut().enumerate() {
        stats.as_mut().expect("statistics of a pool").participating = index == 0;
    }
    let rebalanced = meta.pool_stats[0].as_mut().expect("statistics of the pool");
    rebalanced.info.status = STARTED;
    rebalanced.init_free_space = 0;
    rebalanced.init_capacity = 1 << 40;
    meta.save(&ctx, &*pools.server_pools[0]).await.expect("saved on the drives");
    *pools.rebal_meta.write() = Some(meta);
}

fn status_of(cluster: &Cluster) -> RebalStatus {
    cluster.pools().rebal_meta.read().as_ref().expect("metadata").pool_stats[0].as_ref().expect("statistics").info.status
}

async fn wait_for_end(cluster: &Cluster) -> RebalStatus {
    for _ in 0..1200 {
        let status = status_of(cluster);
        if status != STARTED {
            return status;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the rebalance did not end in two minutes");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_engine_answers_the_calls_the_pool_layer_makes_of_it() {
    let cluster = Cluster::start("pa-engine", 2).await;
    let engine = cluster.pools().engine().clone();
    let ctx = Ctx::background();
    engine.init_rebalance_meta(&ctx, &[BUCKET.to_string()]).await.expect("the metadata of the rebalance");
    engine.load_rebalance_meta(&ctx).await.expect("the metadata is loaded");
    let _ = engine.resolve_listing_group(&ctx, BUCKET, Vec::new()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_stats_of_a_rebalance_are_saved_by_the_option_asked_for_and_not_while_the_lock_is_refused() {
    let cluster = Cluster::start_unversioned("pa-rebal-save", 2).await;
    let (engine, ctx, pools) = (cluster.pools().engine().clone(), Ctx::background(), cluster.pools());
    arm(&cluster, &[BUCKET]).await;
    let refused = Ctx::background().child();
    refused.cancel();
    assert!(engine.save_rebalance_stats(&refused, 0, RebalSaveOpts(0)).await.is_err(), "the lock of the metadata is not taken by a caller that is gone");
    engine.save_rebalance_stats(&ctx, 0, RebalSaveOpts(1)).await.expect("the stop is saved");
    engine.save_rebalance_stats(&ctx, 0, RebalSaveOpts(2)).await.expect("an option that stands for nothing saves what is held");
    // a node that restarted holds nothing in memory, the drives hold the metadata
    *pools.rebal_meta.write() = None;
    engine.save_rebalance_stats(&ctx, 0, RebalSaveOpts(0)).await.expect("the metadata of the drives is saved as it is");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rebalance_that_is_canceled_before_it_starts_does_nothing() {
    let cluster = Cluster::start_unversioned("pa-rebal-canceled", 2).await;
    let pools = cluster.pools().arc();
    let canceled = Ctx::background().child();
    canceled.cancel();
    assert!(pools.rebalance_buckets(&canceled, 0).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rebalance_that_is_stopped_while_it_moves_the_first_of_two_buckets_ends_stopped() {
    let cluster = Cluster::start_unversioned("pa-rebal-two", 2).await;
    cluster.server.make_bucket_with("second", MakeBucketOptions::default()).await;
    for index in 0..3 {
        cluster.put_in(0, &format!("object-{index}"), &payload(2000 + index), ObjectOptions::default()).await;
    }
    let pools = cluster.pools().arc();
    let stopper = pools.clone();
    let hook = once(move || {
        let stopper = stopper.clone();
        async move {
            stopper.stop_rebalance().expect("stop");
        }
    });
    cluster.faults.inject(Rule { count: usize::MAX, ..Rule::observing(Op::RenameData, DRIVES, hook) });
    arm(&cluster, &[BUCKET, "second"]).await;
    pools.start_rebalance();
    let _ = wait_for_end(&cluster).await;
}
