//! The heal of the objects of a set in the cases that decide whether the caller tries the drive again: a bucket that cannot be
//! healed, a listing that loses one drive, and a set whose drives are all healing already.
use crate::fixture::{BUCKET, Cluster, DRIVES, V1};
use s3lite_ctx::Ctx;
use s3lite_services::cmd::*;
use s3lite_testkit::drive_faults::{Op, Rule};
use s3lite_types::cmd::StorageError;
use std::sync::Arc;
use std::time::Duration;

struct Bed {
    cluster: Cluster,
    set: Arc<ErasureObjects>,
    ctx: Ctx,
}

impl Bed {
    async fn start(tag: &str) -> Bed {
        let cluster = Cluster::start(tag, 1).await;
        cluster.put_version(0, "o", V1, 100).await;
        let set = cluster.pools().server_pools[0].sets[0].clone();
        Bed { cluster, set, ctx: Ctx::background().child() }
    }

    /// Starts the background heal over the object layer that the node has now.
    async fn init_healing(&self) {
        let layer = self.cluster.server.app.infra.object_layer().expect("the object layer");
        init_background_healing(self.cluster.server.app, &self.ctx, layer).await;
    }

    async fn heal(&self) -> anyhow::Result<()> {
        self.heal_buckets(&[BUCKET.to_string()]).await
    }

    async fn heal_buckets(&self, buckets: &[String]) -> anyhow::Result<()> {
        let disk = self.set.get_disks().into_iter().flatten().next().expect("a drive");
        let tracker = Arc::new(SharedHealingTracker::new(init_healing_tracker(disk, "heal-paths", self.cluster.pools().sys()), self.cluster.server.app));
        tokio::time::timeout(Duration::from_secs(120), self.set.heal_erasure_set(&self.ctx, buckets, tracker)).await.expect("the heal ends")
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_that_the_heal_of_buckets_refuses_is_tried_again_by_the_caller() {
    let bed = Bed::start("pa-paths-bucket").await;
    bed.init_healing().await;
    let healed = bed.heal_buckets(&["ghost".to_string()]).await;
    assert!(healed.is_err(), "the bucket is healed again by the caller");
    bed.ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_listing_that_loses_one_drive_of_the_set_is_enough_for_the_heal() {
    let bed = Bed::start("pa-paths-one-drive").await;
    bed.init_healing().await;
    bed.cluster.faults.inject(Rule { error: StorageError::FaultyDisk, ..Rule::failing(Op::WalkDir, 0) });
    bed.heal().await.expect("a majority of the drives listed the bucket");
    bed.ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_set_whose_drives_are_all_healing_has_nothing_to_heal_from() {
    let bed = Bed::start("pa-paths-all-healing").await;
    bed.init_healing().await;
    for disk in bed.set.get_disks().into_iter().flatten() {
        let mut tracker = init_healing_tracker(disk, "everything-healing", bed.cluster.pools().sys());
        tracker.save(bed.cluster.server.app, &bed.ctx).await.expect("the tracker of the drive");
    }
    let mut healing = 0;
    for _ in 0..40 {
        healing = bed.set.get_online_disks_with_healing_and_info(true).await.2;
        if healing as usize == DRIVES {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert_eq!(healing as usize, DRIVES, "every drive reports that it is healing");
    bed.heal().await.expect("the heal is ended as a success");
    bed.ctx.cancel();
}
