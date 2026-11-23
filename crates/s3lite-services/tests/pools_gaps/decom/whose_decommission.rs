use s3lite_services::cmd::{DecomError, PoolDecommissionControl, PoolDecommissionInfo, TierSlot};
use crate::fixture::{
    BUCKET, Cluster, DRIVES, V1, V2, committed_in, delete_of, delete_v1_from_first_pool, once,
    once_when, payload,
};
use crate::warm::{Removal, TIER, register_tier, transition_in};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{ObjectOptions, ObjectRef, PartRef, ReadRequest, UploadRef};
use s3lite_services::admin_types::{TRACE_DECOMMISSION, TraceInfo};
use s3lite_types::cmd::{CompletePart, StorageError};
use s3lite_testkit::drive_faults::{Op, Rule};
use s3lite_testkit::services_server::reader_of;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use crate::decom::decommission_that::{after_the_move_of_w, decommission_first_pool};

/// A pool 0 that holds nothing but the free version that a transitioned version left when it was deleted.
async fn node_with_a_free_version(tag: &str) -> (Cluster, Arc<crate::warm::MemoryTier>) {
    let cluster = Cluster::start(tag, 2).await;
    let tier = register_tier(&cluster);
    let written = cluster.put_version(0, "o", V1, 300).await;
    transition_in(&cluster, 0, "o", &written).await;
    cluster.delete("o", delete_of(V1)).await.expect("the delete");
    assert!(cluster.has_entry(0, "o"), "the free version of the tier object is all that is left");
    (cluster, tier)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_free_version_whose_tier_is_gone_keeps_the_pool_until_the_tier_is_configured_again() {
    let (cluster, _tier) = node_with_a_free_version("pg-decom-free-no-tier").await;
    cluster.server.app.tiers.tier_config_mgr.concrete_manager().drivercache.write().remove(TIER);

    let info = decommission_first_pool(&cluster).await;

    assert!(info.failed && !info.complete, "{info:?}");
    assert!(cluster.has_entry(0, "o"), "the free version is the only record of the remote object");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_free_version_whose_remote_object_is_gone_is_removed() {
    let (cluster, tier) = node_with_a_free_version("pg-decom-free-object-gone").await;
    tier.answer_removals(Removal::ObjectGone);

    let info = decommission_first_pool(&cluster).await;

    assert!(info.complete && !info.failed, "{info:?}");
    assert!(!cluster.has_entry(0, "o"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_free_version_whose_tier_refuses_the_removal_keeps_the_pool() {
    let (cluster, tier) = node_with_a_free_version("pg-decom-free-refused").await;
    tier.answer_removals(Removal::Refuses);

    let info = decommission_first_pool(&cluster).await;

    assert!(info.failed && !info.complete, "{info:?}");
    assert!(cluster.has_entry(0, "o"));
}

/// A node whose version V1 of "w" has moved, with the answer that the drives of the first pool give to the read of
/// the metadata of "w" from the moment its source is retired.
async fn decommission_with_source_drives_answering(tag: &str, error: StorageError) -> (Cluster, PoolDecommissionInfo) {
    let cluster = Cluster::start(tag, 2).await;
    cluster.put_version(0, "w", V1, 300).await;
    let faults = cluster.faults.clone();
    cluster.faults.inject(after_the_move_of_w(&cluster, move || {
        for drive in 0..DRIVES {
            faults.inject(Rule { error, ..Rule::failing(Op::ReadXl, drive) });
        }
    }));
    let info = decommission_first_pool(&cluster).await;
    cluster.faults.clear();
    (cluster, info)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_source_whose_drives_are_all_gone_cannot_prove_the_move_and_fails_the_decommission() {
    let (cluster, info) = decommission_with_source_drives_answering("pg-decom-drives-gone", StorageError::DiskNotFound).await;

    assert!(info.failed && !info.complete, "{info:?}");
    assert!(cluster.holds(1, "w", V1).await, "the moved copy is there");
}

#[tokio::test(flavor = "multi_thread")]
async fn drives_that_do_not_know_the_object_prove_that_it_is_absent() {
    for (tag, error) in [("pg-decom-no-file", StorageError::FileNotFound), ("pg-decom-no-volume", StorageError::VolumeNotFound)] {
        let (cluster, info) = decommission_with_source_drives_answering(tag, error).await;

        assert!(info.complete && !info.failed, "{tag}: {info:?}");
        assert!(cluster.holds(1, "w", V1).await && !cluster.has_entry(0, "w"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn drives_that_fail_to_read_the_object_cannot_prove_anything_and_fail_the_decommission() {
    let (_, info) = decommission_with_source_drives_answering("pg-decom-drives-faulty", StorageError::FaultyDisk).await;

    assert!(info.failed && !info.complete, "{info:?}");
}

#[test]
fn a_decommission_error_reads_as_its_text() {
    assert_eq!(DecomError { err: "the pool is busy".to_string() }.to_string(), "the pool is busy");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_source_whose_metadata_is_corrupt_after_the_move_cannot_prove_it_and_fails_the_decommission() {
    let cluster = Cluster::start("pg-decom-corrupt-source", 2).await;
    cluster.put_version(0, "w", V1, 300).await;
    let paths = cluster.drive_paths();
    cluster.faults.inject(after_the_move_of_w(&cluster, move || {
        for path in &paths[..DRIVES] {
            std::fs::write(std::path::Path::new(path).join(BUCKET).join("w").join("xl.meta"), b"not the metadata of an object").expect("corrupted");
        }
    }));

    let info = decommission_first_pool(&cluster).await;
    cluster.faults.clear();

    assert!(info.failed && !info.complete, "{info:?}");
    assert!(cluster.holds(1, "w", V1).await, "the moved copy is there");
}

#[tokio::test(flavor = "multi_thread")]
async fn drives_that_deny_an_object_that_they_still_hold_are_corrupt_and_not_proof_of_absence() {
    let cluster = Cluster::start("pg-decom-denied-entry", 2).await;
    cluster.put_version(0, "w", V1, 300).await;
    let faults = cluster.faults.clone();
    cluster.faults.inject(after_the_move_of_w(&cluster, move || {
        for drive in 0..DRIVES {
            faults.inject(Rule { error: StorageError::FileNotFound, ..Rule::failing(Op::ReadXl, drive) });
            faults.inject(Rule::failing(Op::DeleteVersion, drive));
        }
    }));

    let info = decommission_first_pool(&cluster).await;
    cluster.faults.clear();

    assert!(info.failed && !info.complete, "{info:?}");
    assert!(cluster.has_entry(0, "w"), "the source stays");
}
