//! The rebalance of a node whose caller is gone before a bucket is taken.
use crate::fixture::{Cluster, V1};
use crate::rebalance::arm_pool;
use s3lite_ctx::Ctx;
use s3lite_services::cmd::*;

#[tokio::test(flavor = "multi_thread")]
async fn a_rebalance_whose_caller_is_gone_ends_canceled_with_a_bucket_pending_and_with_none() {
    let cluster = Cluster::start("pa-cancel-rebal", 2).await;
    cluster.put_version(0, "o", V1, 100).await;
    arm_pool(&cluster, 0).await;
    let gone = Ctx::background().child();
    gone.cancel();
    let result = cluster.pools().arc().rebalance_buckets(&gone, 0).await;
    assert!(result.is_err(), "the bucket that is pending is not taken");

    // every bucket of the pool is done already: the goal is reached, and the caller is told that it is gone
    let pools = cluster.pools().arc();
    pools.init_rebalance_meta(&Ctx::background(), &[]).await.expect("the metadata of the rebalance");
    let result = pools.rebalance_buckets(&gone, 0).await;
    assert!(result.is_err(), "nothing is pending, the caller is gone");
}
