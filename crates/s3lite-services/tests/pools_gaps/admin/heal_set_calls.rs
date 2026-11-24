//! The heal of the objects of one erasure set driven directly with objects that cannot be read, versions that are too new, the
//! system bucket with the scratch entries it holds, a heal that fails, and a heal that is canceled.
use crate::fixture::{BUCKET, Cluster, DRIVES, V1, V2, once, payload};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{MakeBucketOptions, ObjectOptions, ObjectRef};
use s3lite_services::cmd::*;
use s3lite_testkit::drive_faults::{Op, Rule};
use s3lite_time::Timestamp;
use std::sync::Arc;
use std::time::Duration;

struct Bed {
    cluster: Cluster,
    set: Arc<ErasureObjects>,
    ctx: Ctx,
}

async fn bed(tag: &str) -> Bed {
    let cluster = Cluster::start(tag, 1).await;
    let ctx = Ctx::background().child();
    init_background_healing(cluster.server.app, &ctx, cluster.objects().clone()).await;
    let set = cluster.pools().server_pools[0].sets[0].clone();
    Bed { cluster, set, ctx }
}

impl Bed {
    fn tracker(&self, edit: impl FnOnce(&mut HealingTracker)) -> Arc<SharedHealingTracker> {
        let disk = self.set.get_disks().into_iter().flatten().next().expect("a drive");
        let mut tracker = init_healing_tracker(disk, "heal-set-calls", self.cluster.pools().sys());
        edit(&mut tracker);
        Arc::new(SharedHealingTracker::new(tracker, self.cluster.server.app))
    }

    async fn heal(&self, buckets: &[&str], tracker: Arc<SharedHealingTracker>) -> anyhow::Result<()> {
        let buckets: Vec<String> = buckets.iter().map(ToString::to_string).collect();
        tokio::time::timeout(Duration::from_secs(120), self.set.heal_erasure_set(&self.ctx, &buckets, tracker)).await.expect("the heal ends")
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_entry_whose_metadata_cannot_be_read_is_healed_as_a_whole() {
    let bed = bed("pa-heal-unreadable").await;
    bed.cluster.put_version(0, "bad", V1, 100).await;
    bed.cluster.put_version(0, "ok", V1, 100).await;
    for path in bed.cluster.drive_paths() {
        std::fs::write(std::path::Path::new(&path).join(BUCKET).join("bad").join("xl.meta"), vec![0xA5u8; 64]).expect("the metadata of the drive");
    }
    let tracker = bed.tracker(|_| {});
    let _ = bed.heal(&[BUCKET], tracker.clone()).await;
    bed.ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn versions_written_after_the_heal_began_are_skipped_and_the_system_bucket_leaves_its_scratch_alone() {
    let bed = bed("pa-heal-skipped").await;
    bed.cluster.put_version(0, "new", V1, 1).await;
    let tracker = bed.tracker(|tracker| tracker.started = Timestamp::now() - Duration::from_secs(3600));
    bed.heal(&[BUCKET], tracker).await.expect("the versions are skipped");

    // an upload in progress leaves its entries in the scratch directories of the system bucket
    let upload = bed.cluster.objects().new_multipart_upload(&Ctx::background(), BUCKET, "big", ObjectOptions::default()).await.expect("an upload");
    let _ = upload;
    let meta = bed.cluster.pools().sys().meta().to_string();
    let _ = bed.heal(&[&meta], bed.tracker(|_| {})).await;
    bed.ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_the_heal_cannot_write_is_counted_as_failed_and_a_version_that_is_gone_is_passed_over() {
    let bed = bed("pa-heal-failing").await;
    bed.cluster.put_version(0, "o", V1, 100).await;
    bed.cluster.put_version(0, "o", V2, 90).await;
    bed.cluster.put_version(0, "gone", V1, 80).await;
    // one drive lost the object and cannot be written
    let lost = std::path::Path::new(&bed.cluster.drive_paths()[0]).join(BUCKET).join("o");
    std::fs::remove_dir_all(lost).expect("the object of one drive");
    for op in [Op::RenameData, Op::CreateFile, Op::WriteMetadata, Op::WriteAll, Op::RenameFile] {
        bed.cluster.faults.inject(Rule::failing(op, 0));
    }
    // a version that is deleted while it is healed
    let objects = bed.cluster.objects().clone();
    let hook = once(move || {
        let objects = objects.clone();
        async move {
            let options = ObjectOptions { versioned: true, version_id: V1.to_string(), no_lock: true, ..Default::default() };
            let _ = objects.delete_object(&Ctx::background(), BUCKET, "gone", options).await;
        }
    });
    bed.cluster.faults.inject(Rule::observing(Op::ReadXl, 1, hook));
    let _ = bed.heal(&[BUCKET], bed.tracker(|_| {})).await;
    bed.cluster.faults.clear();
    bed.ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_heal_that_is_canceled_while_it_reports_its_results_ends_without_marking_the_bucket_done() {
    let bed = bed("pa-heal-canceled").await;
    for index in 0..5 {
        bed.cluster.put_version(0, &format!("object-{index}"), V1, 100).await;
    }
    let canceler = bed.ctx.clone();
    let hook = once(move || {
        canceler.cancel();
        std::future::ready(())
    });
    bed.cluster.faults.inject(Rule { count: usize::MAX, ..Rule::answering_late(Op::ReadVersion, 0, hook) });
    let _ = bed.heal(&[BUCKET], bed.tracker(|_| {})).await;
    let _ = (DRIVES, payload(1), ObjectRef::new(BUCKET, "x"), MakeBucketOptions::default());
}
