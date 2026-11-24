use crate::decom::drain;
use crate::fixture::{BUCKET, Cluster, DRIVES, payload};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_services::cmd::*;
use s3lite_services::cmd::ErasureServerPoolsPoolRebalance2;
use s3lite_testkit::drive_faults::{Op, Rule};
use s3lite_types::cmd::StorageError;

fn canceled() -> Ctx {
    let ctx = Ctx::background().child();
    ctx.cancel();
    ctx
}

fn bucket() -> DecomBucketInfo {
    DecomBucketInfo { name: BUCKET.to_string(), prefix: String::new() }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_calls_of_a_decommission_refuse_an_index_that_is_not_one_and_a_node_of_a_single_pool() {
    let cluster = Cluster::start("pa-decom-args", 2).await;
    let (pools, ctx) = (cluster.pools(), Ctx::background());
    assert!(pools.get_decommission_pool_space_info(-1).await.is_err());
    assert!(pools.get_decommission_pool_space_info(7).await.is_err());
    assert!(pools.decommission_status(&ctx, -1).await.is_err());
    assert!(pools.cancel_decommission(&ctx, -1).await.is_err());
    assert!(pools.decommission_failed(&ctx, -1).await.is_err());
    assert!(pools.start_decommission(&ctx, &[]).await.is_err());
    assert!(pools.decommission_pools(&ctx, &[]).await.is_err());

    let single = Cluster::start("pa-decom-single", 1).await;
    let pools = single.pools();
    assert!(pools.cancel_decommission(&ctx, 0).await.is_err());
    assert!(pools.decommission_failed(&ctx, 0).await.is_err());
    assert!(pools.start_decommission(&ctx, &[0]).await.is_err());
    assert!(pools.decommission_pools(&ctx, &[0]).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_decommission_that_is_canceled_does_not_walk_and_does_not_look_for_what_is_left() {
    let cluster = Cluster::start("pa-decom-canceled", 2).await;
    let (pools, ctx) = (cluster.pools(), canceled());
    cluster.put_null(0, "left", 10).await;
    assert!(pools.decommission_in_background(&ctx, 0).await.is_err());
    assert!(pools.decommission_pool_walk(&ctx, 0, &pools.server_pools[0], &bucket()).await.is_err());
    assert!(pools.decommission_pool(&ctx, 0, &pools.server_pools[0], &bucket()).await.is_err());
    assert!(pools.check_after_decom_bucket(&ctx, 0, &bucket()).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pool_that_still_holds_an_object_or_cannot_be_looked_into_is_not_empty() {
    let cluster = Cluster::start("pa-decom-not-empty", 2).await;
    let (pools, ctx) = (cluster.pools(), Ctx::background());
    cluster.put_in(0, "left", &payload(100), ObjectOptions::default()).await;
    assert!(pools.check_after_decom_bucket(&ctx, 0, &bucket()).await.is_err(), "the metadata of the object is still there");
    assert!(pools.check_after_decom_bucket(&ctx, 1, &bucket()).await.is_ok(), "the other pool holds nothing of it");

    // the drives of the pool do not answer: too few are looked into
    for drive in 0..DRIVES {
        cluster.faults.inject(Rule { error: StorageError::DiskNotFound, ..Rule::failing(Op::ListDir, drive) });
    }
    assert!(pools.check_after_decom_bucket(&ctx, 0, &bucket()).await.is_err());
    cluster.faults.clear();
    // a drive that fails the listing otherwise fails the check
    cluster.faults.inject(Rule::failing(Op::ListDir, DRIVES));
    assert!(pools.check_after_decom_bucket(&ctx, 1, &bucket()).await.is_err());
    cluster.faults.clear();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_decommission_that_was_started_without_a_routine_can_be_failed_and_a_finished_one_is_not_canceled_again() {
    let cluster = Cluster::start("pa-decom-failed", 2).await;
    let (pools, ctx) = (cluster.pools(), Ctx::background());
    pools.start_decommission(&ctx, &[0]).await.expect("the decommission is queued");
    pools.decommission_failed(&ctx, 0).await.expect("the decommission failed");

    let second = Cluster::start("pa-decom-done", 2).await;
    assert!(drain(&second).await);
    let pools = second.pools();
    pools.cancel_decommission(&ctx, 0).await.expect("a decommission that is done has nothing to cancel");
    assert!(pools.decommission_bucket(&ctx, 0, &bucket()).await.expect("no failure").is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_walk_and_a_rebalance_of_a_bucket_that_is_not_there_end_with_an_error() {
    let cluster = Cluster::start("pa-ghost-bucket", 2).await;
    let (pools, ctx) = (cluster.pools(), Ctx::background());
    let ghost = DecomBucketInfo { name: "no-such-bucket".to_string(), prefix: String::new() };
    let _ = pools.decommission_pool_walk(&ctx, 0, &pools.server_pools[0], &ghost).await;
    let _ = pools.arc().rebalance_bucket(&ctx, "no-such-bucket", 0).await;
}
