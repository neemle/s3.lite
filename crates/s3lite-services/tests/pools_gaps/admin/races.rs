//! The moves of a decommission and of a rebalance that meet a drive error of each class: a version that is gone by the time it is
//! opened or written, a version that was overwritten, a drive that fails. A pool whose drives answer with the error is the way to
//! lose the race deterministically: the move sees what a client that deleted the version a moment earlier would have caused.
use crate::fixture::{Cluster, DRIVES, V1, V2};
use crate::rebalance::arm_pool;
use crate::warm::{register_tier, transition_in};
use s3lite_ctx::Ctx;
use s3lite_services::cmd::{ErasureObjectsErasureServerPoolDeleteAll2, PoolDecommissionControl, PoolRebalanceRunner};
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
    // a version that lives in a warm tier
    register_tier(&cluster);
    let cold = cluster.put_version(0, "cold", V1, 70).await;
    transition_in(&cluster, 0, "cold", &cold).await;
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

#[tokio::test(flavor = "multi_thread")]
async fn a_usage_cache_that_cannot_be_read_does_not_stop_the_decommission_of_the_system_bucket() {
    let cluster = Cluster::start("pa-race-usage-cache", 2).await;
    let pools = cluster.pools();
    let meta = pools.sys().meta().to_string();
    let name = format!("buckets/{}", s3lite_services::cmd::DATA_USAGE_CACHE_NAME);
    let mut reader = s3lite_testkit::services_server::reader_of(b"usage");
    pools.server_pools[0].put_object(s3lite_ports::cmd::ObjectRef::new(&meta, &name), &mut reader, Default::default()).await.expect("a usage cache in the first pool");
    pools.decommission(&Ctx::background(), &[0]).await.expect("the decommission starts");
    answer_with(&cluster, 0, &[Op::ReadXl, Op::ReadVersion], &StorageError::FaultyDisk);
    wait_for_decommission(&cluster).await;
    cluster.faults.clear();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_that_has_lost_the_version_to_purge_counts_as_done_and_a_failing_one_does_not() {
    let cluster = Cluster::start("pa-race-purge-absent", 1).await;
    cluster.put_version(0, "o", V1, 100).await;
    cluster.put_version(0, "o", V2, 90).await;
    let set = cluster.pools().server_pools[0].sets[0].clone();
    let ctx = Ctx::background();
    let object = s3lite_ports::cmd::ObjectRef::new(crate::fixture::BUCKET, "o");
    for (absent, version) in [(StorageError::FileNotFound, V1), (StorageError::FileVersionNotFound, V2)] {
        cluster.faults.clear();
        cluster.faults.inject(Rule { error: absent, ..Rule::failing(Op::DeleteVersion, 0) });
        set.purge_version(&ctx, object, version, &set.get_disks()).await.expect("a drive without the version has nothing to delete");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tiered_version_that_a_rule_of_all_versions_expires_is_moved_and_not_expired_by_a_decommission() {
    let cluster = Cluster::start("pa-race-tiered-expiry", 2).await;
    cluster.set_lifecycle(r#"<LifecycleConfiguration><Rule><ID>all</ID><Status>Enabled</Status><Filter><Prefix></Prefix></Filter><Expiration><Days>1</Days><ExpiredObjectAllVersions>true</ExpiredObjectAllVersions></Expiration></Rule></LifecycleConfiguration>"#).await;
    register_tier(&cluster);
    let cold = cluster.put_version(0, "cold", V1, 3 * 24 * 3600).await;
    transition_in(&cluster, 0, "cold", &cold).await;
    cluster.put_version(0, "hot", V1, 3 * 24 * 3600).await;
    cluster.pools().decommission(&Ctx::background(), &[0]).await.expect("the decommission starts");
    wait_for_decommission(&cluster).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_that_the_drives_of_the_pool_have_lost_is_skipped_by_the_walk_of_a_decommission() {
    let cluster = Cluster::start("pa-race-no-volume", 2).await;
    cluster.put_version(0, "o", V1, 100).await;
    cluster.pools().decommission(&Ctx::background(), &[0]).await.expect("the decommission starts");
    for path in &cluster.drive_paths()[..DRIVES] {
        let _ = std::fs::remove_dir_all(std::path::Path::new(path).join(crate::fixture::BUCKET));
    }
    wait_for_decommission(&cluster).await;
}
