//! The start of the auto heal and the choice of the drives that it heals: a layer that is not the pools, a drive that fails or holds a
//! tracker that is not finished, and a format that cannot be healed.
use crate::fixture::{Cluster, DRIVES};
use s3lite_ctx::Ctx;
use s3lite_services::cmd::*;
use s3lite_testkit::drive_faults::{Op, Rule};
use s3lite_testkit::faulty_objects::FaultyObjects;
use s3lite_types::cmd::{Endpoints, StorageError};

#[tokio::test(flavor = "multi_thread")]
async fn the_auto_heal_starts_only_over_the_server_pools() {
    let cluster = Cluster::start("pa-spawn-layer", 2).await;
    FaultyObjects::install(cluster.server.app);
    let layer = cluster.server.app.infra.object_layer().expect("the object layer");
    init_auto_heal(&Ctx::background(), layer).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_that_holds_an_unfinished_tracker_is_healed_and_one_that_fails_is_passed_over() {
    let cluster = Cluster::start("pa-spawn-local", 2).await;
    let (pools, ctx) = (cluster.pools(), Ctx::background());
    let disks = pools.server_pools[0].sets[0].get_disks();
    let (failing, healing) = (disks[0].clone().expect("a drive"), disks[1].clone().expect("a drive"));
    cluster.faults.inject(Rule { error: StorageError::FaultyDisk, ..Rule::failing(Op::DiskInfo, 0) });
    let mut tracker = init_healing_tracker(healing.clone(), "spawn-local", pools.sys());
    tracker.save(cluster.server.app, &ctx).await.expect("the tracker of the drive");
    let listed = get_local_disks_to_heal(&pools.deps.drives, pools.deps.host).await;
    assert!(listed.0.contains(&healing.endpoint()), "the drive that holds a tracker is healed");
    assert!(!listed.0.contains(&failing.endpoint()), "a drive that fails is not unformatted");
    cluster.faults.clear();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_whose_format_cannot_be_healed_leaves_the_replaced_drives_for_the_next_tick() {
    let cluster = Cluster::start("pa-spawn-format", 2).await;
    let (pools, ctx) = (cluster.pools(), Ctx::background());
    let disk = pools.server_pools[0].sets[0].get_disks()[0].clone().expect("a drive");
    pools.deps.heal.background_heal_state().push_heal_local_disks(&Endpoints(vec![disk.endpoint()]));
    for drive in 0..2 * DRIVES {
        cluster.faults.inject(Rule { error: StorageError::FaultyDisk, ..Rule::failing(Op::ReadAll, drive) });
    }
    heal_replaced_disks(&ctx, pools).await;
    cluster.faults.clear();
}
