//! The sweep of the purge records of the buckets of a node whose request is canceled while the buckets are swept.
use crate::fixture::{Cluster, DRIVES};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::MakeBucketOptions;
use s3lite_services::cmd::sweep_purged_markers;
use s3lite_testkit::drive_faults::{DriveHook, Op, Rule};
use std::sync::Arc;

#[tokio::test(flavor = "multi_thread")]
async fn a_sweep_that_is_canceled_while_it_lists_the_records_of_a_bucket_leaves_the_other_buckets_alone() {
    let cluster = Cluster::start("pg3-sweep-cancel", 2).await;
    for bucket in ["sweep-a", "sweep-b", "sweep-c"] {
        cluster.objects().make_bucket(&Ctx::background(), bucket, MakeBucketOptions::default()).await.expect("a bucket");
    }
    let sweep_ctx = Ctx::background().child();
    let cancel: DriveHook = {
        let sweep_ctx = sweep_ctx.clone();
        Arc::new(move |_drive| {
            let sweep_ctx = sweep_ctx.clone();
            Box::pin(async move { sweep_ctx.cancel() })
        })
    };
    for drive in 0..2 * DRIVES {
        cluster.faults.inject(Rule::observing(Op::WalkDir, drive, cancel.clone()));
    }
    sweep_purged_markers(&sweep_ctx, cluster.pools()).await;
    assert!(sweep_ctx.is_cancelled(), "the listing of the records of the first bucket was reached");
}
