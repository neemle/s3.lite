//! The pool record a node of pools keeps on its drives: the one it writes when the drives hold none, the one it
//! keeps when they already name its own pools in their order, the one it cannot read, and the decommission a node
//! resumes from a record that leaves one open.
use super::*;
use crate::erasure_server_pool::pool_engine_tests::TestEngine;
use crate::erasure_server_pool::pool_fixture_tests::configured_writable_pools_with_engine;
use crate::erasure_server_pool_decom::{POOL_META_NAME, POOL_META_VERSION_V1};

/// The command line the fixture gives the pool at `index` of a node with `drives` drives in every pool.
fn pool_cmd_line(index: usize, drives: usize) -> String {
    format!("/data/pool-{index}/disk-{{0...{}}}", drives - 1)
}

/// A pool record naming those command lines, with a decommission left open on the pool at `open`.
fn record_naming(cmd_lines: &[String], open: Option<usize>) -> PoolMeta {
    PoolMeta {
        version: POOL_META_VERSION_V1,
        pools: cmd_lines.iter().enumerate().map(|(index, cmd_line)| PoolStatus {
            cmd_line: cmd_line.clone(),
            id: index as i32,
            decommission: if Some(index) == open { Some(PoolDecommissionInfo::default()) } else { None },
            ..Default::default()
        }).collect(),
        dont_save: false,
    }
}

/// The pools a record leaves with an open decommission, as the resume routine is handed them.
fn open_decommission(cmd_lines: &[&str]) -> Vec<PoolStatus> {
    cmd_lines.iter().enumerate().map(|(index, cmd_line)| PoolStatus {
        cmd_line: cmd_line.to_string(),
        id: index as i32,
        decommission: Some(PoolDecommissionInfo::default()),
        ..Default::default()
    }).collect()
}

/// The pool record the drives of the first pool hold.
async fn record_on_the_drives(pools: &ErasureServerPools) -> PoolMeta {
    let mut read = PoolMeta::default();
    read.load(&Ctx::background(), pools.server_pools[0].as_ref(), &pools.server_pools)
        .await.expect("a pool record was written to the drives");
    read
}

/// The pools the pool layer asked to decommission, waiting for the routine a node starts at boot to get that far.
async fn decommission_calls_of_the_boot_routine(engine: &TestEngine) -> Vec<i32> {
    for _ in 0..200 {
        let calls = engine.decommission_calls();
        if !calls.is_empty() {
            return calls;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    engine.decommission_calls()
}

#[tokio::test]
async fn a_node_whose_drives_hold_no_pool_record_writes_one_for_every_pool_it_has() {
    let (pools, _drives, engine) = configured_writable_pools_with_engine(2, 4, |_, _, _| {});
    let ctx = Ctx::background();

    pools.initialize(&ctx).await.expect("a node that has no record yet writes one");

    let adopted = pools.pool_meta.read().clone();
    assert_eq!(adopted.version, POOL_META_VERSION_V1, "the record of this version carries its version");
    assert!(!adopted.dont_save, "a node that has loaded a record may save it from now on");
    assert_eq!(adopted.pools.iter().map(|pool| pool.cmd_line.as_str()).collect::<Vec<_>>(),
        [pool_cmd_line(0, 4).as_str(), pool_cmd_line(1, 4).as_str()],
        "the record names every pool of this node in the order of its command line");
    assert_eq!(adopted.pools.iter().map(|pool| pool.id).collect::<Vec<_>>(), [0, 1], "every pool is numbered by its place");
    assert!(adopted.pools.iter().all(|pool| pool.decommission.is_none()), "no pool of a fresh node is being decommissioned");

    let written = record_on_the_drives(&pools).await;
    assert_eq!(written.pools.len(), 2, "the record is saved on the drives of every pool, so the first pool can be retired");
    assert_eq!(written.pools[1].cmd_line, pool_cmd_line(1, 4));
    assert!(engine.decommission_calls().is_empty(), "a record with no open decommission resumes nothing");
}

#[tokio::test]
async fn a_pool_record_that_names_the_pools_of_this_node_in_their_order_is_kept_exactly_as_it_is() {
    let (pools, _drives, engine) = configured_writable_pools_with_engine(2, 4, |_, _, _| {});
    let ctx = Ctx::background();

    // The record a node wrote earlier: it numbers its pools the way an older command line did, and the second
    // pool finished its decommission.
    let remembered = PoolMeta {
        version: POOL_META_VERSION_V1,
        pools: [pool_cmd_line(0, 4), pool_cmd_line(1, 4)].iter().enumerate().map(|(index, cmd_line)| PoolStatus {
            cmd_line: cmd_line.clone(),
            id: 7,
            decommission: (index == 1).then(|| PoolDecommissionInfo { complete: true, ..Default::default() }),
            ..Default::default()
        }).collect(),
        dont_save: false,
    };
    remembered.save(&ctx, &pools.server_pools).await.expect("the record of an earlier boot is on the drives");

    pools.initialize(&ctx).await.expect("a record that already fits the pools of this node needs no rewrite");

    let adopted = pools.pool_meta.read().clone();
    assert_eq!(adopted.pools.iter().map(|pool| pool.id).collect::<Vec<_>>(), [7, 7], "the record of the drives is adopted as it is, not rebuilt");
    assert!(adopted.pools[1].decommission.as_ref().expect("the finished decommission of the second pool is kept").complete);
    let on_the_drives = record_on_the_drives(&pools).await;
    assert_eq!(on_the_drives.pools[0].id, 7, "nothing was written over the record the drives already held");
    assert!(engine.decommission_calls().is_empty(), "a decommission that finished is not resumed");
}

#[tokio::test]
async fn a_damaged_pool_record_leaves_the_node_without_decommission_state_and_the_file_alone() {
    let (pools, _drives, engine) = configured_writable_pools_with_engine(2, 4, |_, _, _| {});
    let ctx = Ctx::background();
    let damaged = b"pool.bin written by a version this node cannot read";

    save_config(&ctx, pools.server_pools[0].as_ref(), POOL_META_NAME, damaged).await.expect("a drive takes any bytes");

    pools.initialize(&ctx).await.expect("an unusable record does not keep the node from starting");

    let adopted = pools.pool_meta.read().clone();
    assert_eq!(adopted.pools.iter().map(|pool| pool.id).collect::<Vec<_>>(), [0, 1], "the node still knows its own pools");
    assert!(adopted.pools.iter().all(|pool| pool.decommission.is_none()), "the decommission state of an unreadable record is given up");
    let left = read_config(&ctx, pools.server_pools[0].as_ref(), POOL_META_NAME).await.expect("the record is still on the drives");
    assert_eq!(left, damaged, "a record that cannot be read is left for an administrator to inspect");
    assert!(engine.decommission_calls().is_empty(), "a record that was given up resumes nothing");
}

#[tokio::test]
async fn a_pool_record_the_drives_cannot_answer_for_stops_the_node_from_starting() {
    let (pools, _drives, _engine) = configured_writable_pools_with_engine(2, 4, |_, _, drive| drive.failure = Some(StorageError::DiskNotFound));

    let error = pools.initialize(&Ctx::background()).await.expect_err("a node that cannot read its pool record does not start");
    assert!(s3lite_errkit::find::<_, InsufficientReadQuorum>(&error).is_some(), "the node reports the drives that cannot answer, not a missing record: {error}");
    assert!(pools.pool_meta.read().dont_save, "the record a node never loaded is never adopted, so it is never saved over");
}

#[tokio::test]
async fn a_node_whose_drives_refuse_the_pool_record_it_writes_does_not_start() {
    let (pools, _drives, _engine) = configured_writable_pools_with_engine(2, 4, |_, _, drive| drive.file_write_failure = Some(StorageError::DiskFull));

    pools.initialize(&Ctx::background()).await.expect_err("a node that cannot write its pool record does not start");
    assert!(pools.pool_meta.read().dont_save, "a record that never reached the drives is not adopted either");
}

#[tokio::test]
async fn a_record_that_would_resume_the_decommission_of_a_pool_this_node_does_not_have_is_an_error() {
    let (pools, _drives, engine) = configured_writable_pools_with_engine(2, 4, |_, _, _| {});
    let ctx = Ctx::background();
    let gone = "/data/pool-9/disk-{0...3}".to_string();

    // The record of a node whose command line lost a pool while its decommission was still running.
    record_naming(&[pool_cmd_line(0, 4), gone.clone()], Some(1)).save(&ctx, &pools.server_pools).await.unwrap();

    let error = pools.initialize(&ctx).await.expect_err("a decommission cannot be resumed for a pool that is not here");
    assert_eq!(error.to_string(), format!("unexpected state present for decommission status pool({gone}) not found"));
    assert!(engine.decommission_calls().is_empty(), "nothing is resumed for a pool this node does not have");
}

#[tokio::test]
async fn a_node_that_boots_over_a_record_with_an_open_decommission_resumes_it() {
    let (pools, _drives, engine) = configured_writable_pools_with_engine(2, 4, |_, _, _| {});
    let ctx = Ctx::background();

    record_naming(&[pool_cmd_line(0, 4), pool_cmd_line(1, 4)], Some(0)).save(&ctx, &pools.server_pools).await.unwrap();

    pools.initialize_resuming_after(&ctx, Duration::ZERO).await.expect("the decommission the record left open resumes");

    assert_eq!(decommission_calls_of_the_boot_routine(&engine).await, vec![0], "the pool the record left open is decommissioned again");
}

#[tokio::test]
async fn the_node_that_does_not_hold_the_first_drive_of_a_pool_resumes_nothing() {
    let (pools, _drives, engine) = configured_writable_pools_with_engine(2, 4, |_, _, _| {});
    let ctx = Ctx::background();

    record_naming(&[pool_cmd_line(0, 4), pool_cmd_line(1, 4)], Some(0)).save(&ctx, &pools.server_pools).await.unwrap();

    // A node of a deployment whose first drive of that pool sits on another host: only the host holding it
    // resumes the decommission, so the record is read everywhere but resumed once.
    let mut topology = pools.deps.app.cells.rt.endpoints.write();
    topology.0[0].endpoints.0[0].is_local = false;
    drop(topology);

    pools.initialize_resuming_after(&ctx, Duration::ZERO).await.expect("every node reads the record");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(engine.decommission_calls().is_empty(), "the node that holds no first drive of the pool starts no resume routine");
}

#[tokio::test]
async fn a_resumed_decommission_the_administration_starts_needs_no_second_try() {
    let (pools, _drives, engine) = configured_writable_pools_with_engine(2, 4, |_, _, _| {});
    engine.answer_decommission(vec![Ok(()), Ok(())]);

    pools.clone().resume_decommission(Ctx::background(), vec![0, 1], open_decommission(&[pool_cmd_line(0, 4).as_str()]), Duration::ZERO).await;

    assert_eq!(engine.decommission_calls(), vec![0, 1], "both pools the record left open are decommissioned in one call");
    assert!(engine.restart_calls().is_empty(), "a decommission that started needs no restarted routine");
}

#[tokio::test]
async fn a_resumed_decommission_that_finds_another_one_running_restarts_its_routines() {
    let (pools, _drives, engine) = configured_writable_pools_with_engine(2, 4, |_, _, _| {});
    engine.answer_decommission(vec![Err(anyhow::Error::new(PoolOpError::DecommissionAlreadyRunning))]);

    pools.clone().resume_decommission(Ctx::background(), vec![0, 1], open_decommission(&[pool_cmd_line(0, 4).as_str(), pool_cmd_line(1, 4).as_str()]), Duration::ZERO).await;

    assert_eq!(engine.restart_calls(), vec![0, 1], "the routine of a decommission a previous run left running is restarted for each pool");
}

#[tokio::test(start_paused = true)]
async fn a_resumed_decommission_the_drives_refuse_for_a_transient_reason_is_tried_again() {
    let (pools, _drives, engine) = configured_writable_pools_with_engine(2, 4, |_, _, drive| drive.failure = Some(StorageError::DiskNotFound));
    engine.answer_decommission(vec![Err(anyhow::Error::new(StorageError::DiskNotFound)), Ok(())]);

    pools.clone().resume_decommission(Ctx::background(), vec![0], open_decommission(&[pool_cmd_line(0, 4).as_str()]), Duration::ZERO).await;

    assert_eq!(engine.decommission_calls(), vec![0, 0], "a decommission the drives refused for a transient reason is asked again");
    assert!(engine.restart_calls().is_empty(), "a refused decommission is retried, not restarted");
}

#[tokio::test]
async fn a_resumed_decommission_cancelled_while_the_cluster_settles_asks_for_nothing() {
    let (pools, _drives, engine) = configured_writable_pools_with_engine(2, 4, |_, _, _| {});
    let ctx = Ctx::background();
    ctx.cancel();

    pools.clone().resume_decommission(ctx, vec![0], open_decommission(&[pool_cmd_line(0, 4).as_str()]), Duration::from_secs(1)).await;

    assert!(engine.decommission_calls().is_empty(), "a decommission stopped before it starts is not resumed");
}
