//! The rebalance state a node of pools carries: the record it reads from the drives it boots over, the statistics a
//! pool that joined in the middle of a rebalance gets, the space of every pool that starts a new rebalance, and what
//! the routines that move data may ask of that record while it runs.
use super::*;
use crate::erasure_server_pool::pool_fixture_tests::{configured_writable_pools, offline_pools, writable_pools, WRITABLE_BUCKET};
use crate::erasure_server_pool_rebalance::{RebalanceInfo, REBAL_NONE, REBAL_STARTED};

/// A version of a size the layout describes: 100 bytes over 2 data and 1 parity block.
fn moved_version() -> FileInfo {
    let mut info = FileInfo { name: "archive/photo.jpg".to_string(), size: 100, is_latest: true, ..Default::default() };
    info.erasure.data_blocks = 2;
    info.erasure.parity_blocks = 1;
    info
}

/// The report of one drive of a pool, as the storage information of the node carries it.
fn drive_report(pool_index: i64, total_space: u64, available_space: u64) -> admin_types::Disk {
    admin_types::Disk { pool_index, total_space, available_space, ..Default::default() }
}

/// The record a node reads back from the drives of its first pool.
async fn record_on_the_drives(pools: &ErasureServerPools) -> RebalanceMeta {
    let mut read = RebalanceMeta::default();
    read.load(&Ctx::background(), pools.server_pools[0].as_ref()).await.expect("the record is on the drives");
    read
}

#[tokio::test]
async fn a_node_whose_drives_hold_no_rebalance_record_starts_without_one() {
    let (pools, _drives) = writable_pools(2, 4);

    pools.load_rebalance_meta(&Ctx::background()).await.expect("a node that never ran a rebalance has nothing to load");
    assert!(pools.rebal_meta.read().is_none(), "no rebalance is running on this node");
}

#[tokio::test]
async fn a_rebalance_record_the_drives_cannot_answer_is_logged_and_the_node_starts_anyway() {
    let (pools, _drives) = configured_writable_pools(1, 4, |_, _, drive| drive.failure = Some(StorageError::DiskNotFound));

    pools.load_rebalance_meta(&Ctx::background()).await.expect("an unreadable record is logged, not returned");
    assert!(pools.rebal_meta.read().is_none(), "a record that cannot be read starts no rebalance");
}

#[tokio::test]
async fn a_node_that_boots_over_drives_holding_a_rebalance_record_reads_it_and_keeps_every_pool_it_names() {
    let (pools, _drives) = writable_pools(2, 4);
    let ctx = Ctx::background();

    let id = pools.init_rebalance_meta(&ctx, &[WRITABLE_BUCKET.to_string()]).await.unwrap();

    // The state of a node that boots over drives that already hold the record: the record is not in memory yet.
    *pools.rebal_meta.write() = None;
    pools.load_rebalance_meta(&ctx).await.unwrap();

    let loaded = pools.rebal_meta.read().clone().expect("the record of the drives is loaded");
    assert_eq!(loaded.id, id);
    assert_eq!(loaded.pool_stats.len(), 2, "the record of a node that already has both pools needs no statistics added");
    assert_eq!(loaded.pool_stats[0].as_ref().unwrap().buckets, [WRITABLE_BUCKET]);
}

#[tokio::test]
async fn a_record_that_names_fewer_pools_than_the_node_has_gets_statistics_for_the_rest() {
    let (pools, _drives) = writable_pools(2, 4);
    let ctx = Ctx::background();

    // The record a node with one pool wrote, read back by the same node after a second pool joined.
    let one_pool = RebalanceMeta {
        id: "rebalance-1".to_string(),
        percent_free_goal: 0.25,
        pool_stats: vec![Some(RebalanceStats { buckets: vec![WRITABLE_BUCKET.to_string()], ..Default::default() })],
        ..Default::default()
    };
    one_pool.save(&ctx, pools.server_pools[0].as_ref()).await.unwrap();

    *pools.rebal_meta.write() = None;
    pools.load_rebalance_meta(&ctx).await.unwrap();

    assert_eq!(pools.find_index(0), 0, "the pool the record already named keeps its statistics");
    assert_eq!(pools.find_index(1), 1, "the pool that joined can receive rebalanced data");

    let written = record_on_the_drives(&pools).await;
    assert_eq!(written.id, "rebalance-1", "the extended record keeps the rebalance it belongs to");
    assert_eq!(written.pool_stats.len(), 2, "the extended record is written back to the drives");
    let joined = written.pool_stats[1].as_ref().expect("the new pool has statistics");
    assert_eq!((joined.num_objects, joined.num_versions, joined.bytes), (0, 0, 0), "nothing has moved out of it yet");
    assert!(!joined.participating, "a pool that joins mid-rebalance starts with default statistics");
}

#[tokio::test]
async fn a_node_that_runs_no_rebalance_has_no_record_to_extend() {
    let pools = offline_pools(2, 4);

    pools.update_rebalance_stats(&Ctx::background()).await.unwrap();
    assert!(pools.rebal_meta.read().is_none(), "there is no record to bring up to date");
}

#[test]
fn a_pool_index_is_found_only_while_the_record_holds_statistics_for_it() {
    let pools = offline_pools(2, 4);
    assert_eq!(pools.find_index(0), 0, "without a record every index answers the zero the nil record answered");

    *pools.rebal_meta.write() = Some(RebalanceMeta {
        pool_stats: vec![Some(RebalanceStats::default()), None],
        ..Default::default()
    });
    assert_eq!(pools.find_index(1), 1, "a pool the record names is found, statistics or none");
    assert_eq!(pools.find_index(2), -1, "a pool this node does not have is not in the record");
    assert_eq!(pools.find_index(-1), -1, "no pool is at a negative index");
}

#[tokio::test]
async fn a_new_rebalance_records_the_space_of_every_pool_and_the_buckets_it_moves() {
    let (pools, _drives) = configured_writable_pools(2, 4, |pool, _, drive| {
        if pool == 0 {
            // The drives of the first pool are nearly full: the rebalance moves data out of them.
            drive.free_space = 1 << 30;
        }
    });
    let ctx = Ctx::background();

    let started_at = pools.deps.clock.now();
    let id = pools.init_rebalance_meta(&ctx, &[WRITABLE_BUCKET.to_string(), "videos".to_string()]).await.unwrap();
    assert!(!id.is_empty(), "the rebalance is named by an id the administrator can ask for");

    let meta = pools.rebal_meta.read().clone().expect("a started rebalance keeps its record in memory");
    assert_eq!(meta.id, id);
    assert_eq!(meta.percent_free_goal, 0.5, "half of the capacity of the node is free");
    assert_eq!(meta.pool_stats.len(), 2, "one entry per pool of this node");

    let draining = meta.pool_stats[0].as_ref().unwrap();
    assert_eq!((draining.init_free_space, draining.init_capacity), (1 << 32, 1 << 42), "four nearly full drives");
    assert_eq!(draining.buckets, [WRITABLE_BUCKET, "videos"]);
    assert!(draining.rebalanced_buckets.is_empty());
    assert!(draining.participating, "a pool with less free space than the goal gives its data away");
    assert_eq!(draining.info.status, REBAL_STARTED);
    assert!(draining.info.start_time >= started_at && draining.info.start_time <= pools.deps.clock.now(), "the rebalance starts now");

    let staying = meta.pool_stats[1].as_ref().unwrap();
    assert_eq!((staying.init_free_space, staying.init_capacity), ((1 << 42) - (1 << 32), 1 << 42));
    assert!(!staying.participating, "a pool with more free space than the goal keeps its data");
    assert_eq!(staying.info.status, REBAL_NONE);

    let written = record_on_the_drives(&pools).await;
    assert_eq!(written.id, id, "the record of a new rebalance is written to the drives of the first pool");
    assert_eq!(written.percent_free_goal, 0.5);
    assert_eq!(written.pool_stats[0].as_ref().unwrap().init_free_space, 1 << 32);
    assert_eq!(written.pool_stats[1].as_ref().unwrap().participating, false);
}

#[tokio::test]
async fn a_rebalance_whose_record_the_drives_refuse_to_write_starts_nothing() {
    let (pools, _drives) = configured_writable_pools(2, 4, |_, _, drive| drive.file_write_failure = Some(StorageError::DiskAccessDenied));

    let error = pools.init_rebalance_meta(&Ctx::background(), &[WRITABLE_BUCKET.to_string()]).await.unwrap_err();
    assert!(pools.rebal_meta.read().is_none(), "a rebalance with no record on the drives does not start: {error:#}");
}

#[test]
fn the_space_of_a_pool_is_the_sum_of_the_drives_that_name_a_pool_this_node_has() {
    let pools = offline_pools(2, 1);

    let spaces = pools.pool_spaces(&[
        drive_report(0, 1000, 100),
        drive_report(0, 500, 50),
        drive_report(1, 70, 7),
        // A drive whose endpoint names no pool: the report of such a drive carries -1, and a peer that has a pool
        // this node does not have yet reports its drives with an index past the end (upstream issue 16500).
        drive_report(-1, 999, 999),
        drive_report(2, 5, 5),
    ]);

    assert_eq!(spaces.len(), 2, "one entry per pool of this node");
    assert_eq!((spaces[0].total_space, spaces[0].available_space), (1500, 150));
    assert_eq!((spaces[1].total_space, spaces[1].available_space), (70, 7));
}

#[test]
fn the_next_bucket_of_a_pool_comes_only_from_a_pool_that_takes_part() {
    let pools = offline_pools(2, 4);
    assert_eq!(pools.next_rebal_bucket(0), (String::new(), false), "no rebalance is running");

    *pools.rebal_meta.write() = Some(RebalanceMeta {
        id: "rebalance-1".to_string(),
        pool_stats: vec![
            Some(RebalanceStats {
                buckets: vec!["photos".to_string(), "videos".to_string()],
                participating: true,
                info: RebalanceInfo { status: REBAL_STARTED, ..Default::default() },
                ..Default::default()
            }),
            None,
        ],
        ..Default::default()
    });

    assert_eq!(pools.next_rebal_bucket(0), ("photos".to_string(), true), "the first bucket still waiting for this pool");
    assert_eq!(pools.next_rebal_bucket(1), (String::new(), false), "a pool the record gives no statistics to moves nothing");

    let mut guard = pools.rebal_meta.write();
    let stats = guard.as_mut().unwrap().pool_stats[0].as_mut().unwrap();
    stats.info.status = REBAL_COMPLETED;
    drop(guard);
    assert_eq!(pools.next_rebal_bucket(0), (String::new(), false), "a pool that finished moving gives no more buckets");

    let mut guard = pools.rebal_meta.write();
    let stats = guard.as_mut().unwrap().pool_stats[0].as_mut().unwrap();
    stats.info.status = REBAL_STARTED;
    stats.participating = false;
    drop(guard);
    assert_eq!(pools.next_rebal_bucket(0), (String::new(), false), "a pool that keeps its data gives no buckets");

    let mut guard = pools.rebal_meta.write();
    let stats = guard.as_mut().unwrap().pool_stats[0].as_mut().unwrap();
    stats.participating = true;
    stats.buckets.clear();
    drop(guard);
    assert_eq!(pools.next_rebal_bucket(0), (String::new(), false), "every bucket of that pool has been moved");
}

#[test]
fn a_bucket_a_pool_has_finished_moving_leaves_its_pending_list_once() {
    let pools = offline_pools(2, 4);
    pools.bucket_rebalance_done("photos", 0);
    assert!(pools.rebal_meta.read().is_none(), "a node with no rebalance running records no finished bucket");

    *pools.rebal_meta.write() = Some(RebalanceMeta {
        pool_stats: vec![Some(RebalanceStats { buckets: vec!["photos".to_string(), "videos".to_string()], ..Default::default() }), None],
        ..Default::default()
    });

    pools.bucket_rebalance_done("unknown", 0);
    let untouched = pools.rebal_meta.read().clone().unwrap();
    assert_eq!(untouched.pool_stats[0].as_ref().unwrap().buckets, ["photos", "videos"], "a bucket that pool never had is not recorded");
    assert!(untouched.pool_stats[0].as_ref().unwrap().rebalanced_buckets.is_empty());

    pools.bucket_rebalance_done("photos", 0);
    let moved = pools.rebal_meta.read().clone().unwrap();
    assert_eq!(moved.pool_stats[0].as_ref().unwrap().buckets, ["videos"], "the moved bucket leaves the pending list");
    assert_eq!(moved.pool_stats[0].as_ref().unwrap().rebalanced_buckets, ["photos"], "and joins the list of the ones that moved");

    pools.bucket_rebalance_done("photos", 1);
    assert!(pools.rebal_meta.read().as_ref().unwrap().pool_stats[1].is_none(), "a pool without statistics records nothing");
}

#[test]
fn the_statistics_of_a_pool_count_the_versions_that_leave_it() {
    let pools = offline_pools(2, 4);
    pools.update_pool_stats(0, "photos", &moved_version());
    assert!(pools.rebal_meta.read().is_none(), "a node with no rebalance running counts nothing");

    *pools.rebal_meta.write() = Some(RebalanceMeta {
        pool_stats: vec![Some(RebalanceStats::default()), None],
        ..Default::default()
    });

    pools.update_pool_stats(0, "photos", &moved_version());
    let counted = pools.rebal_meta.read().as_ref().unwrap().pool_stats[0].as_ref().unwrap().clone();
    assert_eq!((counted.num_objects, counted.num_versions, counted.bytes), (1, 1, 150), "100 bytes over 2 data and 1 parity block");
    assert_eq!((counted.bucket.as_str(), counted.object.as_str()), ("photos", "archive/photo.jpg"), "the last version that left the pool");
}
