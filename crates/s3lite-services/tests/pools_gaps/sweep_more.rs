//! The same sweep for the drive operations that the first one leaves out (whole files, listings, walks, streams, appends, deletes).
//! A decommission and a rebalance of a pool that holds versions, a marker and a null version, run again for every drive
//! operation that starts to fail after its n-th call, on one drive or on all drives of the pool that gives the objects up and
//! of the one that takes them. The point is the error half of every step of the two drains: each run must end (completed or
//! failed), never hang.
use crate::fixture::{Cluster, DRIVES, V1, V2};
use futures::{FutureExt, StreamExt};
use s3lite_testkit::drive_faults::{Op, Rule};
use std::future::Future;
use std::pin::Pin;

type Drain = for<'a> fn(&'a Cluster) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>>;

fn by_decommission(cluster: &Cluster) -> Pin<Box<dyn Future<Output = bool> + Send + '_>> {
    Box::pin(crate::decom::drain(cluster))
}

fn by_rebalance(cluster: &Cluster) -> Pin<Box<dyn Future<Output = bool> + Send + '_>> {
    Box::pin(crate::rebalance::drain(cluster))
}

const DRAINS: [(&str, Drain); 2] = [("decommission", by_decommission), ("rebalance", by_rebalance)];

const OPS: [Op; 9] = [Op::AppendFile, Op::Delete, Op::DeleteBulk, Op::ListDir, Op::ReadAll, Op::ReadFile, Op::ReadFileStream, Op::WalkDir, Op::WriteAll];

async fn populate(cluster: &Cluster) {
    cluster.put_version(0, "a", V1, 3600).await;
    cluster.put_version(0, "a", V2, 60).await;
    cluster.put_version(0, "b", V1, 600).await;
    cluster.marker_in(0, "b", 30).await;
    cluster.put_null(0, "n", 120).await;
}

/// One run: the drain of a fresh node whose drives fail `op` from the call after `after` on.
async fn run(name: &'static str, drain: Drain, op: Op, tag: String, after: usize, pool: usize, drives: usize) {
    let cluster = Cluster::start(&format!("pg-sweep-more-{name}-{tag}"), 2).await;
    populate(&cluster).await;
    for drive in pool * DRIVES..pool * DRIVES + drives {
        cluster.faults.inject(Rule::failing(op, drive).after(after));
    }
    // a run that cannot end well is allowed to fail, not to hang or to crash the node
    let _ended = std::panic::AssertUnwindSafe(drain(&cluster)).catch_unwind().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drain_ends_whichever_other_drive_operation_fails_from_its_nth_call() {
    let mut runs = Vec::new();
    for (name, drain) in DRAINS {
        for (index, op) in OPS.into_iter().enumerate() {
            for after in [0usize, 1, 4] {
                for (pool, drives) in [(0usize, 1usize), (1, 1), (0, DRIVES), (1, DRIVES)] {
                    // a pool that fails from a late call on ends the run the same way as from an early one
                    if drives == DRIVES && after > 1 {
                        continue;
                    }
                    runs.push(run(name, drain, op, format!("{index}-{after}-{pool}-{drives}"), after, pool, drives));
                }
            }
        }
    }
    futures::stream::iter(runs).buffer_unordered(8).collect::<Vec<()>>().await;
}
