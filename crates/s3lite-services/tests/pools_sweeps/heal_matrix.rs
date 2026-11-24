//! The healing of objects with every combination of the options of a heal (a dry run, removal of what is dangling, recreation,
//! deep scan, parity update, no lock) and of the version, on every damaged state of the drives, and with the drives lost.
use crate::fixture::{BUCKET, Cluster, V1, V2};
use crate::scenarios::set_up;
use crate::states::{STATES, prepared};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{ObjectLayer, ObjectRef};
use s3lite_services::admin_types::{HEAL_DEEP_SCAN, HEAL_NORMAL_SCAN, HealOpts};
use s3lite_testkit::drive_faults::Op;

fn options_of(mask: u32) -> HealOpts {
    let on = |bit: u32| mask & (1 << bit) != 0;
    HealOpts { dry_run: on(0), remove: on(1), recreate: on(2), scan_mode: if on(3) { HEAL_DEEP_SCAN } else { HEAL_NORMAL_SCAN }, update_parity: on(4), no_lock: on(5), ..Default::default() }
}

/// Every object and version of the scenarios healed with every combination of the options.
pub async fn healing_options(cluster: &Cluster) {
    let (ctx, objects) = (Ctx::background(), cluster.objects());
    for mask in 0..64 {
        let options = options_of(mask);
        for (name, version) in [("a", ""), ("a", V1), ("a", V2), ("b/c", ""), ("gone", ""), ("big", ""), ("missing", ""), ("", "")] {
            let _ = objects.heal_object(&ctx, ObjectRef::new(BUCKET, name), version, options.clone()).await;
        }
        if mask % 8 == 0 {
            let _ = objects.heal_bucket(&ctx, BUCKET, options.clone()).await;
            let _ = objects.heal_bucket(&ctx, "missing-bucket", options.clone()).await;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn every_combination_of_the_options_of_a_heal_on_every_damaged_state() {
    let cluster = Cluster::start("heal-matrix-states", 2).await;
    for (_name, plan) in STATES {
        prepared(&cluster, plan).await;
        healing_options(&cluster).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_healing_with_the_drives_lost_at_each_call_of_a_kind() {
    let cluster = Cluster::start("heal-matrix-outages", 2).await;
    let (_name, plan) = STATES[10];
    for op in [Op::ReadXl, Op::ReadVersion, Op::ReadAll, Op::ReadFile, Op::ReadFileStream, Op::CheckParts, Op::RenameData, Op::WriteMetadata, Op::DeleteVersion, Op::UpdateMetadata, Op::CreateFile, Op::RenameFile] {
        cluster.faults.sweep_loss(op, None, Some(4), 3, || prepared(&cluster, plan), || async { crate::scenarios::healing(&cluster).await }).await;
        cluster.faults.sweep_loss(op, Some(0..4), None, 3, || prepared(&cluster, plan), || async { crate::scenarios::healing(&cluster).await }).await;
    }
    let _ = set_up;
}
