//! Where a name lives and where a new one goes when the pools disagree about it: a pool whose record of the name is
//! damaged, the pools a caller asked to skip because they are being emptied, a node with no room for a write, and the
//! parity the node reports when no storage class sets one.
use crate::erasure_server_pool::pool_drive_tests::TestDrive;
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::*;
use s3lite_ctx::Ctx;
use std::sync::Arc;

const BODY: &[u8] = b"the bytes the name holds";

fn at(secs: i64) -> s3lite_time::Timestamp {
    s3lite_time::Timestamp::from_secs_nanos(secs, 0)
}

async fn write_into_pool(pools: &ErasureServerPools, pool: usize, secs: i64) {
    let mut body = body_of(BODY);
    let options = ObjectOptions { m_time: at(secs), ..Default::default() };
    pools.server_pools[pool].put_object(ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, options).await.unwrap();
}

/// The pool is being decommissioned.
fn decommission(pools: &ErasureServerPools, pool: usize) {
    let mut meta = pools.pool_meta.read().clone();
    meta.dont_save = true;
    while meta.pools.len() < 2 {
        meta.pools.push(PoolStatus::default());
    }
    meta.pools[pool].decommission = Some(PoolDecommissionInfo { start_size: 400, ..Default::default() });
    *pools.pool_meta.write() = meta;
}

/// The data of `pool` is being moved away by a rebalance.
fn rebalance(pools: &ErasureServerPools, pool: usize) {
    let stats = |participating: bool| Some(RebalanceStats { participating, info: RebalanceInfo { status: REBAL_STARTED, ..Default::default() }, ..Default::default() });
    *pools.rebal_meta.write() = Some(RebalanceMeta { id: "rebalance-1".into(), pool_stats: (0..2).map(|index| stats(index == pool)).collect(), ..Default::default() });
}

/// The record of the writable name on the first pool is no valid record on any of its drives.
fn damage_the_first_pool(drives: &[Arc<TestDrive>]) {
    for drive in &drives[..4] {
        drive.hold_xl_meta(WRITABLE_BUCKET, WRITABLE_OBJECT, b"this is no xl.meta".to_vec());
    }
}

fn without_room(_pool: usize, _disk: usize, drive: &mut TestDrive) {
    drive.total_space = 0;
    drive.free_space = 0;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pool_whose_record_of_the_name_is_damaged_ends_the_lookup_with_that_damage() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool(&pools, 0, 1_700_000_000).await;
    damage_the_first_pool(&drives);
    let ctx = Ctx::background();

    let (_, errors, error) = pools.get_pool_info_existing_with_opts(&ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, Default::default()).await;
    let error = error.expect("the first pool cannot read the name");
    assert!(s3lite_errkit::has(&error, &StorageError::FileCorrupt), "{error:#}");
    assert!(errors.is_empty(), "a damaged name has no pool that holds it");

    let write = pools.get_pool_idx_no_lock(&ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, 10).await.expect_err("a name that cannot be read is not placed again");
    assert!(s3lite_errkit::has(&write, &StorageError::FileCorrupt), "{write:#}");
    let write = pools.get_pool_idx(&ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, 10).await.expect_err("a name that cannot be read is not placed again");
    assert!(s3lite_errkit::has(&write, &StorageError::FileCorrupt), "{write:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_caller_that_skips_the_pools_being_emptied_is_given_the_other_pool_that_holds_the_name() {
    let (pools, _) = writable_pools(2, 4);
    write_into_pool(&pools, 0, 1_700_000_100).await;
    write_into_pool(&pools, 1, 1_700_000_000).await;
    let skipping = ObjectOptions { skip_decommissioned: true, skip_rebalancing: true, ..Default::default() };
    let ctx = Ctx::background();

    let (found, holders, error) = pools.get_pool_info_existing_with_opts(&ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, skipping.clone()).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!((found.index, holders.iter().map(|holder| holder.index).collect::<Vec<_>>()), (0, vec![0, 1]), "the newest copy is served, both pools hold the name");

    decommission(&pools, 0);
    let (found, holders, error) = pools.get_pool_info_existing_with_opts(&ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, skipping.clone()).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!((found.index, holders.iter().map(|holder| holder.index).collect::<Vec<_>>()), (1, vec![1]), "a pool being decommissioned is not offered");

    *pools.pool_meta.write() = Default::default();
    rebalance(&pools, 0);
    let (found, holders, error) = pools.get_pool_info_existing_with_opts(&ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, skipping).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!((found.index, holders.iter().map(|holder| holder.index).collect::<Vec<_>>()), (1, vec![1]), "a pool being rebalanced is not offered");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_without_room_for_a_new_name_refuses_to_place_it() {
    let (pools, _) = configured_writable_pools(2, 4, without_room);
    let ctx = Ctx::background();

    let by_lookup = pools.get_pool_idx_no_lock(&ctx, WRITABLE_BUCKET, "a/new/name", 10).await.expect_err("no pool has room");
    let by_write = pools.get_pool_idx(&ctx, WRITABLE_BUCKET, "a/new/name", 10).await.expect_err("no pool has room");

    for error in [by_lookup, by_write] {
        assert!(s3lite_errkit::find::<_, StorageFull>(&error).is_some(), "{error:#}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_whose_storage_class_sets_no_parity_reports_the_parity_of_its_first_pool() {
    let (pools, _) = writable_pools(2, 4);
    pools.deps.app.cells.cfg.storage_class.set(Default::default());

    let backend = pools.backend_info();

    assert_eq!(backend.standard_sc_parity, pools.server_pools[0].default_parity_count as i32);
    assert_eq!(backend.standard_sc_data, [4 - backend.standard_sc_parity; 2]);
}
