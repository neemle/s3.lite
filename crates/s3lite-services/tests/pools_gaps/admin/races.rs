//! The moves of a decommission and of a rebalance that meet a drive error of each class: a version that is gone by the time it is
//! opened or written, a version that was overwritten, a drive that fails. A pool whose drives answer with the error is the way to
//! lose the race deterministically: the move sees what a client that deleted the version a moment earlier would have caused.
use crate::fixture::{Cluster, DRIVES, V1, V2};
use crate::rebalance::arm_pool;
use s3lite_ctx::Ctx;
use s3lite_services::cmd::{PoolDecommissionControl, PoolRebalanceRunner};
use s3lite_testkit::drive_faults::{Op, Rule};
use s3lite_types::cmd::StorageError;
use std::time::Duration;

const READS: [Op; 5] = [Op::ReadXl, Op::ReadVersion, Op::ReadFile, Op::ReadFileStream, Op::CheckParts];
const WRITES: [Op; 5] = [Op::RenameData, Op::WriteMetadata, Op::CreateFile, Op::DeleteVersion, Op::UpdateMetadata];

fn errors() -> [StorageError; 3] {
    [StorageError::FileNotFound, StorageError::FileVersionNotFound, StorageError::FaultyDisk]
}

/// Objects of the first pool: one version, a history under a marker, and a marker over nothing.
async fn history(tag: &str) -> Cluster {
    let cluster = Cluster::start(tag, 2).await;
    cluster.put_version(0, "hot", V1, 300).await;
    cluster.put_version(0, "hist", V1, 200).await;
    cluster.put_version(0, "hist", V2, 150).await;
    cluster.marker_in(0, "hist", 100).await;
    cluster.put_version(0, "lone", V1, 90).await;
    cluster.marker_in(0, "lone", 80).await;
    cluster
}

fn answer_with(cluster: &Cluster, pool: usize, ops: &[Op], error: &StorageError) {
    for drive in pool * DRIVES..(pool + 1) * DRIVES {
        for op in ops {
            cluster.faults.inject(Rule { error: error.clone(), ..Rule::failing(*op, drive) });
        }
    }
}

async fn wait_for_decommission(cluster: &Cluster) {
    let ctx = Ctx::background();
    for _ in 0..1200 {
        if let Ok(status) = cluster.pools().status(&ctx, 0).await
            && let Some(info) = status.decommission
            && (info.complete || info.failed || info.canceled)
        {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the decommission did not end in two minutes");
}

async fn wait_for_rebalance(cluster: &Cluster) {
    for _ in 0..1200 {
        let status = cluster.pools().rebal_meta.read().as_ref().expect("metadata").pool_stats[0].as_ref().expect("statistics").info.status;
        if status.0 != 1 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the rebalance did not end in two minutes");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_decommission_goes_on_when_the_versions_it_moves_are_gone_and_stops_when_the_drives_fail() {
    for (index, error) in errors().iter().enumerate() {
        // the other pool answers the write of a version or a marker with the error
        let cluster = history(&format!("pa-race-dw-{index}")).await;
        cluster.pools().decommission(&Ctx::background(), &[0]).await.expect("the decommission starts");
        answer_with(&cluster, 1, &WRITES, error);
        wait_for_decommission(&cluster).await;
        cluster.faults.clear();

        // the pool being emptied answers the read of the version with the error
        let cluster = history(&format!("pa-race-dr-{index}")).await;
        cluster.pools().decommission(&Ctx::background(), &[0]).await.expect("the decommission starts");
        answer_with(&cluster, 0, &READS, error);
        wait_for_decommission(&cluster).await;
        cluster.faults.clear();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rebalance_goes_on_when_the_versions_it_moves_are_gone_and_stops_when_the_drives_fail() {
    for (index, error) in errors().iter().enumerate() {
        let cluster = history(&format!("pa-race-rw-{index}")).await;
        arm_pool(&cluster, 0).await;
        answer_with(&cluster, 1, &WRITES, error);
        cluster.pools().arc().start_rebalance();
        wait_for_rebalance(&cluster).await;
        cluster.faults.clear();

        let cluster = history(&format!("pa-race-rr-{index}")).await;
        arm_pool(&cluster, 0).await;
        answer_with(&cluster, 0, &READS, error);
        cluster.pools().arc().start_rebalance();
        wait_for_rebalance(&cluster).await;
        cluster.faults.clear();
    }
}
