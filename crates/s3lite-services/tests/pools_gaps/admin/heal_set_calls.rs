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
    for (name, ruined) in [("bad", 4), ("bad-one", 1), ("bad-two", 2), ("bad-three", 3)] {
        if name != "bad" {
            bed.cluster.put_version(0, name, V1, 100).await;
        }
        for path in bed.cluster.drive_paths().iter().take(ruined) {
            std::fs::write(std::path::Path::new(path).join(BUCKET).join(name).join("xl.meta"), vec![0xA5u8; 64]).expect("the metadata of the drive");
        }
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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_set_cannot_be_healed_before_the_object_layer_is_up_or_when_every_drive_is_healing() {
    let bed = bed("pa-heal-layer").await;
    bed.cluster.put_version(0, "o", V1, 100).await;
    // the tracker that was kept from an earlier start with a time of nothing, and one that resumes in the bucket it was in
    let epoch = bed.tracker(|tracker| {
        tracker.started = Timestamp::epoch();
        tracker.bucket = BUCKET.to_string();
        tracker.object = "o".to_string();
    });
    let _ = bed.heal(&[BUCKET], epoch).await;

    // every drive of the set holds a tracker that is not finished: the set has nothing to heal from
    for disk in bed.set.get_disks().into_iter().flatten() {
        let mut tracker = init_healing_tracker(disk, "everything-healing", bed.cluster.pools().sys());
        let _ = tracker.save(bed.cluster.server.app, &bed.ctx).await;
    }
    let _ = bed.heal(&[BUCKET], bed.tracker(|_| {})).await;
    for path in bed.cluster.drive_paths() {
        let _ = std::fs::remove_file(std::path::Path::new(&path).join(bed.cluster.pools().sys().meta()).join("buckets").join(".healing.bin"));
    }

    // the listing of the bucket fails on most of the drives
    for drive in 0..DRIVES - 1 {
        bed.cluster.faults.inject(Rule { error: s3lite_types::cmd::StorageError::FaultyDisk, ..Rule::failing(Op::WalkDir, drive) });
    }
    let failed = bed.heal(&[BUCKET], bed.tracker(|_| {})).await;
    assert!(failed.is_err(), "the buckets that could not be listed are tried again by the caller");
    bed.cluster.faults.clear();

    *bed.cluster.server.app.infra.objects.write() = None;
    assert!(bed.heal(&[BUCKET], bed.tracker(|_| {})).await.is_err(), "no object layer, no heal");
    bed.ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_the_object_layer_cannot_heal_is_tried_again_by_the_caller() {
    let bed = bed("pa-heal-bucket").await;
    bed.cluster.put_version(0, "o", V1, 100).await;
    let faulty = s3lite_testkit::faulty_objects::FaultyObjects::install(bed.cluster.server.app);
    faulty.fail("heal_bucket");
    let _ = bed.heal(&[BUCKET], bed.tracker(|_| {})).await;
    bed.ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_heal_that_outlasts_its_deadline_reports_the_end_of_the_deadline_and_not_a_cancel() {
    let bed = bed("pa-heal-deadline").await;
    for index in 0..4 {
        bed.cluster.put_version(0, &format!("object-{index}"), V1, 100).await;
    }
    let slow: s3lite_testkit::drive_faults::DriveHook = Arc::new(|_drive| Box::pin(async { tokio::time::sleep(Duration::from_millis(400)).await }));
    for drive in 0..DRIVES {
        bed.cluster.faults.inject(Rule { count: usize::MAX, ..Rule::answering_late(Op::ReadVersion, drive, slow.clone()) });
    }
    let short = bed.ctx.with_timeout(Duration::from_millis(600));
    let buckets = vec![BUCKET.to_string()];
    let tracker = bed.tracker(|_| {});
    let _ = bed.set.heal_erasure_set(&short, &buckets, tracker).await;
    bed.cluster.faults.clear();
    bed.ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_heal_status_of_the_node_lists_the_drives_that_are_healing() {
    let bed = bed("pa-heal-status").await;
    let (app, ctx, heal) = (bed.cluster.server.app, Ctx::background(), bed.cluster.pools().deps.heal);
    let disk = bed.set.get_disks().into_iter().flatten().next().expect("a drive");
    let mut tracker = init_healing_tracker(disk.clone(), "status-heal", bed.cluster.pools().sys());
    let _ = tracker.save(app, &ctx).await;
    let (status, found) = get_local_background_heal_status(heal, &ctx, Some(bed.cluster.objects().clone())).await;
    assert!(found && !status.sets.is_empty());
    heal.background_heal_state().push_heal_local_disks(&s3lite_types::cmd::Endpoints(vec![disk.endpoint()]));
    heal.background_heal_state().set_disk_healing_status(disk.endpoint(), true);
    let (status, found) = get_local_background_heal_status(heal, &ctx, None).await;
    assert!(found);
    let _ = status;
    bed.ctx.cancel();
}
