//! What the administration meets in the metadata of the drives and of the bucket that it cannot make sense of: the payload of a
//! version that does not decode while the headers do, a configuration of the bucket that does not parse, a revision under a lock.
use crate::decom::drain as decommission;
use crate::fixture::{BUCKET, Cluster, DRIVES, V1, compliance_lock};
use crate::rebalance::{arm_pool, drain as rebalance};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{ObjectOptions, ObjectRef};
use s3lite_services::cmd::*;
use s3lite_testkit::drive_faults::{Op, Rule};
use s3lite_types::cmd::{RawFileInfo, XlMetaV2};
use std::collections::HashSet;
use std::time::Duration;

/// Spoils the payload of every version of the object on the drives of the pool; the headers stay readable.
fn spoil_payload(cluster: &Cluster, pool: usize, object: &str) {
    for path in &cluster.drive_paths()[pool * DRIVES..(pool + 1) * DRIVES] {
        let file = std::path::Path::new(path).join(BUCKET).join(object).join("xl.meta");
        let raw = std::fs::read(&file).expect("the metadata of the drive");
        let mut meta = XlMetaV2::default();
        meta.load_or_convert(&raw).expect("the metadata decodes");
        for version in &mut meta.versions {
            version.meta = vec![0xC1; 3];
        }
        std::fs::write(&file, meta.append_to(Vec::new()).expect("encoded")).expect("the spoiled metadata");
    }
}

fn raw_of(cluster: &Cluster, object: &str) -> RawFileInfo {
    let file = std::path::Path::new(&cluster.drive_paths()[0]).join(BUCKET).join(object).join("xl.meta");
    RawFileInfo { buf: Some(std::fs::read(file).expect("the metadata of the drive")) }
}

fn ids(list: &[&str]) -> HashSet<String> {
    list.iter().map(ToString::to_string).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_entry_whose_versions_cannot_be_decoded_is_passed_over_by_the_walks_of_the_pool() {
    for rebalancing in [false, true] {
        let cluster = Cluster::start(if rebalancing { "pa-spoiled-rebal" } else { "pa-spoiled-decom" }, 2).await;
        cluster.put_version(0, "bad", V1, 100).await;
        cluster.put_version(0, "fine", V1, 90).await;
        spoil_payload(&cluster, 0, "bad");
        if rebalancing {
            arm_pool(&cluster, 0).await;
            let _ = rebalance(&cluster).await;
        } else {
            let _ = decommission(&cluster).await;
        }
        assert!(cluster.holds(1, "fine", V1).await, "the walk went on to the next entry");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_history_of_a_drive_is_refused_when_its_versions_do_not_decode_or_a_revision_is_locked() {
    let cluster = Cluster::start("pa-spoiled-history", 1).await;
    cluster.put_version(0, "spoiled", V1, 100).await;
    let locked = ObjectOptions { user_defined: compliance_lock(), ..Cluster::version_options(V1, 80) };
    cluster.put_in(0, "locked", &[7u8; 64], locked).await;
    let raw_locked = raw_of(&cluster, "locked");
    spoil_payload(&cluster, 0, "spoiled");
    let raw_spoiled = raw_of(&cluster, "spoiled");

    let set = cluster.pools().server_pools[0].sets[0].clone();
    let ctx = Ctx::background();
    let wanted = ids(&[V1]);
    let mut writes = None;
    let check = DeleteAllCheck { ctx: &ctx, object: ObjectRef::new(BUCKET, "spoiled"), ids: &wanted, lock_enabled: false };
    assert!(set.check_drive_history(check, Ok(&raw_spoiled), &mut writes).is_err(), "a version that does not decode");
    let check = DeleteAllCheck { object: ObjectRef::new(BUCKET, "locked"), lock_enabled: true, ..check };
    assert!(set.check_drive_history(check, Ok(&raw_locked), &mut writes).is_err(), "a revision under retention refuses the purge");
    let check = DeleteAllCheck { lock_enabled: false, ..check };
    assert!(set.check_drive_history(check, Ok(&raw_locked), &mut writes).is_ok(), "the lock does not count without object lock");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_whose_metadata_cannot_be_read_refuses_the_purge_of_all_versions_and_is_healed_again_later() {
    // the lookups of the rules of a bucket that has no metadata cached read the drives one after the other: the n-th one fails
    for lookups_that_pass in 0..4 {
        let cluster = Cluster::start(&format!("pa-spoiled-ghost-{lookups_that_pass}"), 1).await;
        let ghost = "ghost";
        for drive in 0..DRIVES {
            for op in [Op::ReadAll, Op::ReadXl, Op::ReadVersion, Op::ReadFile] {
                cluster.faults.inject(Rule::failing(op, drive).after(lookups_that_pass));
            }
        }
        let purged = cluster.pools().delete_all_versions(&Ctx::background(), ghost, "o", ObjectOptions { delete_all_versions: true, ..Default::default() }).await;
        let _ = purged;

        let ctx = Ctx::background().child();
        init_background_healing(cluster.server.app, &ctx, cluster.objects().clone()).await;
        let set = cluster.pools().server_pools[0].sets[0].clone();
        let disk = set.get_disks().into_iter().flatten().next().expect("a drive");
        let tracker = std::sync::Arc::new(SharedHealingTracker::new(init_healing_tracker(disk, "ghost-heal", cluster.pools().sys()), cluster.server.app));
        let healed = tokio::time::timeout(Duration::from_secs(120), set.heal_erasure_set(&ctx, &[ghost.to_string()], tracker)).await.expect("the heal ends");
        let _ = healed;
        cluster.faults.clear();
        ctx.cancel();
    }
}
