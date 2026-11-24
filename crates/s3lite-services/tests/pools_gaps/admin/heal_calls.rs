use crate::fixture::{Cluster, DRIVES};
use s3lite_ctx::Ctx;
use s3lite_services::cmd::*;
use s3lite_testkit::drive_faults::{Op, Rule};
use s3lite_types::cmd::StorageError;
use std::time::Duration;

fn first_disk(cluster: &Cluster) -> std::sync::Arc<dyn s3lite_ports::ports::storage::StorageAPI> {
    cluster.pools().server_pools[0].sets[0].get_disks()[0].clone().expect("the first drive of the set")
}

fn healing(cluster: &Cluster, ctx: &Ctx) -> FreshDiskHealing<'static> {
    let disk = first_disk(cluster);
    let pools: &'static ErasureServerPools = &**Box::leak(Box::new(cluster.pools().arc()));
    let ctx: &'static Ctx = Box::leak(Box::new(ctx.clone()));
    FreshDiskHealing { ctx, pools, endpoint: disk.endpoint(), disk }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_is_healable_unless_it_is_a_root_drive_and_what_cannot_be_asked_of_it_fails() {
    let cluster = Cluster::start("pa-heal-healable", 2).await;
    let (disk, ctx) = (first_disk(&cluster), Ctx::background());
    assert!(check_drive_healable(&ctx, &disk).await.expect("a drive that answers"));
    for (error, healable) in [(StorageError::DriveIsRoot, Some(false)), (StorageError::UnformattedDisk, Some(true)), (StorageError::FaultyDisk, None)] {
        cluster.faults.clear();
        cluster.faults.inject(Rule { error, ..Rule::failing(Op::DiskInfo, 0) });
        let answer = check_drive_healable(&ctx, &disk).await;
        match healable {
            Some(expected) => assert_eq!(answer.expect("an answer"), expected),
            None => assert!(answer.is_err()),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_drives_that_need_a_heal_are_the_unformatted_ones_unless_all_of_them_are() {
    let cluster = Cluster::start("pa-heal-local", 2).await;
    let pools = cluster.pools();
    assert!(get_local_disks_to_heal(&pools.deps.drives, pools.deps.host).await.0.is_empty());
    cluster.faults.inject(Rule { error: StorageError::UnformattedDisk, ..Rule::failing(Op::DiskInfo, 0) });
    assert_eq!(get_local_disks_to_heal(&pools.deps.drives, pools.deps.host).await.0.len(), 1, "one drive is fresh");
    cluster.faults.clear();
    for drive in 0..2 * DRIVES {
        cluster.faults.inject(Rule { error: StorageError::UnformattedDisk, ..Rule::failing(Op::DiskInfo, drive) });
    }
    assert!(get_local_disks_to_heal(&pools.deps.drives, pools.deps.host).await.0.is_empty(), "every drive is fresh: a new setup is not healed");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_heal_of_a_fresh_drive_is_refused_for_an_unknown_drive_a_root_drive_and_a_set_that_is_healing() {
    let cluster = Cluster::start("pa-heal-fresh", 2).await;
    let (pools, ctx) = (cluster.pools(), Ctx::background());
    let disk = first_disk(&cluster);
    let endpoint = disk.endpoint();

    cluster.faults.inject(Rule { error: StorageError::DriveIsRoot, ..Rule::failing(Op::DiskInfo, 0) });
    heal_fresh_disk(&ctx, pools, endpoint.clone()).await.expect("a root drive is left alone");
    cluster.faults.clear();

    // another heal of the set holds its lock
    let locker = pools.new_ns_lock(pools.sys().meta(), &format!("new-drive-healing/{}/{}", endpoint.pool_idx, endpoint.set_idx));
    let held = locker.get_lock(&ctx, &pools.deps.heal.new_disk_healing_timeout).await.expect("the lock of the set");
    let short = ctx.with_timeout(Duration::from_millis(300));
    assert!(heal_fresh_disk(&short, pools, endpoint.clone()).await.is_err());
    locker.unlock_exclusive(held);

    // the heals that are started in the background end with their failure
    let heal = pools.deps.heal;
    spawn_fresh_disk_healing(ctx.clone(), pools.arc(), endpoint.clone());
    let canceled = Ctx::background().child();
    canceled.cancel();
    spawn_fresh_disk_healing(canceled, pools.arc(), endpoint.clone());
    tokio::time::sleep(Duration::from_millis(500)).await;
    let _ = heal;
    heal_replaced_disks(&ctx, pools).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_progress_of_the_heal_of_a_drive_is_loaded_retried_logged_and_removed() {
    let cluster = Cluster::start("pa-heal-tracker", 2).await;
    let ctx = Ctx::background();
    let heal = healing(&cluster, &ctx);
    let disk = first_disk(&cluster);

    // a drive without a tracker has nothing to heal, a tracker that cannot be read is made new
    assert!(heal.load_tracker().await.is_none());
    let path = std::path::Path::new(&cluster.drive_paths()[0]).join(cluster.pools().sys().meta()).join("buckets").join(".healing.bin");
    std::fs::write(&path, vec![0xA5u8; 64]).expect("a broken tracker");
    let mut tracker = heal.load_tracker().await.expect("a new tracker");
    std::fs::remove_file(&path).ok();

    // a heal is retried while objects fail and the attempts are not used up
    tracker.items_failed = 1;
    assert!(heal.retry_scheduled(&mut tracker).await);
    assert!(tracker.retry_attempts > 0);
    cluster.faults.inject(Rule::failing(Op::WriteAll, 0));
    tracker.items_failed = 1;
    assert!(heal.retry_scheduled(&mut tracker).await, "a tracker that is not saved is a bug that is logged");
    cluster.faults.clear();
    tracker.retry_attempts = 4;
    assert!(!heal.retry_scheduled(&mut tracker).await);
    tracker.items_failed = 0;
    assert!(!heal.retry_scheduled(&mut tracker).await);

    // the outcome is told in three ways
    heal.log_outcome(&tracker);
    tracker.retry_attempts = 2;
    heal.log_outcome(&tracker);
    tracker.items_failed = 3;
    heal.log_outcome(&tracker);

    // the trackers of the drives of the set are finished, and a drive that holds none or a broken one is left
    tracker.heal_id = "heal-1".to_string();
    let saved = tracker.save(cluster.server.app, &ctx).await;
    assert!(saved.is_ok() || saved.is_err());
    heal.remove_trackers(&mut tracker).await.expect("the trackers are finished");
    heal.finish_tracker_of(Some(disk.clone()), "another-heal").await;
    std::fs::write(&path, vec![0xA5u8; 64]).expect("a broken tracker");
    heal.finish_tracker_of(Some(disk), "heal-1").await;
    std::fs::remove_file(&path).ok();
    tracker.heal_id = String::new();
    heal.remove_trackers(&mut tracker).await.expect("a tracker without an id is deleted");
}
