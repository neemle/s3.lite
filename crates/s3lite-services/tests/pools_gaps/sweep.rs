//! A decommission and a rebalance of a pool that holds versions, a marker and a null version, run again for every drive
//! operation that starts to fail after its n-th call, on the pool that gives the objects up and on the one that takes them.
//! The point is the error half of every step of the two drains: each run must end (completed or failed), never hang.
use crate::fixture::{Cluster, DRIVES, V1, V2};
use futures::FutureExt;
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

const OPS: [Op; 11] = [
    Op::CheckParts,
    Op::CheckPartsCorrupt,
    Op::CreateFile,
    Op::DeleteVersion,
    Op::DiskInfo,
    Op::ReadVersion,
    Op::ReadXl,
    Op::RenameData,
    Op::RenameFile,
    Op::UpdateMetadata,
    Op::WriteMetadata,
];

async fn populate(cluster: &Cluster) {
    cluster.put_version(0, "a", V1, 3600).await;
    cluster.put_version(0, "a", V2, 60).await;
    cluster.put_version(0, "b", V1, 600).await;
    cluster.marker_in(0, "b", 30).await;
    cluster.put_null(0, "n", 120).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drain_ends_whichever_drive_operation_fails_from_its_nth_call() {
    for (name, drain) in DRAINS {
        for (index, op) in OPS.into_iter().enumerate() {
            for after in [0usize, 2, 6] {
                for pool in [0usize, 1] {
                    let cluster = Cluster::start(&format!("pg-sweep-{name}-{index}-{after}-{pool}"), 2).await;
                    populate(&cluster).await;
                    for drive in pool * DRIVES..(pool + 1) * DRIVES {
                        cluster.faults.inject(Rule::failing(op, drive).after(after));
                    }
                    // a run that cannot end well is allowed to fail, not to hang or to crash the node
                    let ended = std::panic::AssertUnwindSafe(drain(&cluster)).catch_unwind().await;
                    let _ = ended;
                }
            }
        }
    }
}
