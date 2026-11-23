use s3lite_services::cmd::{
    ErasureServerPools, PoolRebalanceControl, PoolRebalanceRunner, RebalSaveOpts, RebalStatus,
    RebalanceMeta, RebalanceStats,
};
use crate::fixture::{
    BUCKET, Cluster, DRIVES, V1, V2, V3, committed_in, delete_v1_from_first_pool,
    expire_noncurrent_after_a_day, once, once_when, payload,
};
use crate::warm::{register_tier, transition_in};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{ObjectOptions, ObjectRef, PartRef, ReadRequest, UploadRef};
use s3lite_services::admin_types::{TRACE_REBALANCE, TraceInfo};
use s3lite_types::cmd::CompletePart;
use s3lite_testkit::drive_faults::{DriveHook, Op, Rule};
use s3lite_testkit::services_server::reader_of;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use crate::rebalance::constants::{COMPLETED, STARTED, STOPPED};
use crate::rebalance::rebalance_object::{arm, rebalance, stats_of, status_of, trace_of, wait_for_end};

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_during_the_move_ends_the_rebalance_as_stopped_and_loses_no_object() {
    let cluster = Cluster::start_unversioned("pg-rebal-stop", 2).await;
    let names: Vec<String> = (0..6).map(|index| format!("object-{index}")).collect();
    for (index, name) in names.iter().enumerate() {
        cluster.put_in(0, name, &payload(2000 + index), ObjectOptions::default()).await;
    }
    let pools = cluster.pools().arc();
    let stopped = Arc::new(AtomicBool::new(false));
    let seen = stopped.clone();
    let stopper = pools.clone();
    let hook = once(move || {
        seen.store(true, Ordering::SeqCst);
        stop(stopper.clone())
    });
    cluster.faults.inject(Rule { count: usize::MAX, ..Rule::observing(Op::RenameData, DRIVES, hook) });

    assert_eq!(rebalance(&cluster).await, STOPPED);

    assert!(stopped.load(Ordering::SeqCst));
    assert_eq!(status_of(&cluster, 0), STOPPED, "a stopped rebalance does not hold its pool");
    cluster.faults.clear();
    for (index, name) in names.iter().enumerate() {
        let info = cluster.info(name, "").await.expect("the object is still there");
        assert_eq!(info.size, (2000 + index) as i64, "{name}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_progress_of_a_long_rebalance_is_saved_while_it_runs() {
    let cluster = Cluster::start_unversioned("pg-rebal-progress", 2).await;
    cluster.put_null(0, "slow", 10).await;
    for drive in DRIVES..2 * DRIVES {
        let hook: DriveHook = Arc::new(|_drive| Box::pin(async { tokio::time::sleep(Duration::from_secs(14)).await }));
        cluster.faults.inject(Rule::observing(Op::RenameData, drive, hook));
    }
    let mut trace = trace_of(&cluster);

    arm(&cluster).await;
    cluster.pools().arc().start_rebalance();
    tokio::time::sleep(Duration::from_secs(12)).await;
    assert_eq!(status_of(&cluster, 0), STARTED, "the move is still stalled");
    let saved = trace.events.try_recv().expect("an event");
    assert!(saved.func_name.starts_with("rebalance.SaveMetadata") && saved.path.starts_with("saved at"), "{saved:?}");
    assert_eq!(wait_for_end(&cluster).await, COMPLETED);
    assert!(cluster.has_entry(1, "slow"));
    trace.collect();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_worker_count_that_is_not_a_number_falls_back_to_the_default() {
    // SAFETY: the variable is only read when a rebalance starts, and every reader falls back to the same default.
    unsafe { std::env::set_var("_S3LITE_REBALANCE_WORKERS", "many") };
    let cluster = Cluster::start_unversioned("pg-rebal-workers", 2).await;
    cluster.put_null(0, "w", 10).await;

    assert_eq!(rebalance(&cluster).await, COMPLETED);

    assert!(cluster.has_entry(1, "w") && !cluster.has_entry(0, "w"));
}

#[test]
fn the_save_option_of_a_rebalance_has_a_msgpack_form() {
    let encoded = RebalSaveOpts(1).marshal_msg(vec![0xc0]).expect("encoded");
    assert_eq!(encoded, vec![0xc0, 0x01], "appended to what is there");
    let mut decoded = RebalSaveOpts::default();
    let rest = decoded.unmarshal_msg(&encoded[1..]).expect("decoded");
    assert!(rest.is_empty());
    assert_eq!(decoded, RebalSaveOpts(1));
    assert!(RebalSaveOpts::default().unmarshal_msg(&[0xa1, b'x']).is_err(), "a string is not an option");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_source_that_cannot_be_deleted_after_the_move_keeps_both_copies_and_the_cleanup_reports_it() {
    let cluster = Cluster::start("pg-rebal-source-undeletable", 2).await;
    cluster.put_version(0, "w", V1, 300).await;
    cluster.break_pool(0, Op::DeleteVersion);
    let mut trace = trace_of(&cluster);

    assert_eq!(rebalance(&cluster).await, COMPLETED, "a cleanup that fails does not fail the rebalance");

    cluster.faults.clear();
    assert!(cluster.holds(0, "w", V1).await && cluster.holds(1, "w", V1).await, "the object is in both pools until the cleanup is done");
    let failed = trace.collect().into_iter().filter(|event| event.func_name.starts_with("rebalance.RebalanceRemoveObject") && !event.error.is_empty()).count();
    assert_eq!(failed, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_version_that_a_client_rewrites_while_it_moves_stays_in_the_source() {
    let cluster = Cluster::start("pg-rebal-rewritten", 2).await;
    cluster.put_version(0, "w", V1, 300).await;
    let pools = cluster.pools().arc();
    let hook = once_when(committed_in(&cluster, 1, "w"), move || rewrite_in_first_pool(pools.clone()));
    cluster.faults.inject(Rule { count: usize::MAX, ..Rule::answering_late(Op::RenameData, DRIVES, hook) });

    assert_eq!(rebalance(&cluster).await, COMPLETED);

    let source = cluster.get_in(0, "w", V1).await.expect("the rewritten version stays in the source");
    assert_eq!(source.size, b"rewritten by a client".len() as i64);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_version_that_cannot_be_read_from_the_source_is_tried_three_times_and_stays() {
    let cluster = Cluster::start("pg-rebal-read-fails", 2).await;
    cluster.put_version(0, "unreadable", V1, 300).await;
    cluster.break_pool(0, Op::ReadVersion);
    let mut trace = trace_of(&cluster);

    assert_eq!(rebalance(&cluster).await, COMPLETED);

    cluster.faults.clear();
    assert!(cluster.holds(0, "unreadable", V1).await && !cluster.has_entry(1, "unreadable"));
    let failed = trace.collect().into_iter().filter(|event| event.func_name.starts_with("rebalance.RebalanceObject") && !event.error.is_empty()).count();
    assert_eq!(failed, 3, "the read is tried three times");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_version_that_a_client_deletes_before_it_is_read_is_not_moved() {
    let cluster = Cluster::start("pg-rebal-deleted-before-read", 2).await;
    cluster.put_version(0, "doomed", V1, 300).await;
    let ran = Arc::new(AtomicBool::new(false));
    let pools = cluster.pools().arc();
    let seen = ran.clone();
    let hook = once(move || {
        seen.store(true, Ordering::SeqCst);
        delete_v1_from_first_pool(pools.clone(), "doomed")
    });
    cluster.faults.inject(Rule { count: usize::MAX, ..Rule::observing(Op::ReadVersion, 0, hook) });
    let mut trace = trace_of(&cluster);

    assert_eq!(rebalance(&cluster).await, COMPLETED);

    assert!(ran.load(Ordering::SeqCst));
    assert!(!cluster.has_entry(1, "doomed"), "nothing is moved for a version that is gone");
    let failed = trace.collect().into_iter().filter(|event| event.func_name.starts_with("rebalance.RebalanceObject") && !event.error.is_empty()).count();
    assert_eq!(failed, 0, "a version that is gone is no failure");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pool_within_five_percent_of_the_goal_moves_nothing() {
    let cluster = Cluster::start_unversioned("pg-rebal-goal-reached", 2).await;
    cluster.put_null(0, "stays", 10).await;
    arm(&cluster).await;
    {
        let mut guard = cluster.pools().rebal_meta.write();
        let meta = guard.as_mut().expect("metadata");
        meta.pool_stats[0].as_mut().expect("statistics").init_free_space = (meta.percent_free_goal * (1u64 << 40) as f64) as u64;
    }

    cluster.pools().arc().start_rebalance();

    assert_eq!(wait_for_end(&cluster).await, COMPLETED);
    assert!(cluster.has_entry(0, "stays") && !cluster.has_entry(1, "stays"), "the pool has reached the goal: nothing moves");
    assert_eq!(stats_of(&cluster, 0).num_versions, 0);
}

pub(super) async fn stop(pools: Arc<ErasureServerPools>) {
    pools.stop_rebalance().expect("stop");
}

/// A client rewrites the version V1 of "w" in the first pool.
async fn rewrite_in_first_pool(pools: Arc<ErasureServerPools>) {
    let options = ObjectOptions { versioned: true, version_id: V1.to_string(), no_lock: true, m_time: Cluster::ago(1), ..Default::default() };
    pools.server_pools[0].put_object(ObjectRef::new(BUCKET, "w"), &mut reader_of(b"rewritten by a client"), options).await.expect("the client rewrites the version");
}
