//! The callbacks a delete hands to the set (the metadata evaluation that decides on replication, the retention check) and the
//! version they judge: an unaddressed delete of a bucket whose versioning is off or suspended replaces the null version, so the
//! protection looks at that version even when a newer one is the latest.
use crate::bed::{is_a, set_of};
use crate::fixture::{BUCKET, Cluster, DRIVES, Failure, V1, metadata_gate, replication_to, retention_gate};
use s3lite_ports::cmd::{EvalMetadataFn, ObjectOptions};
use s3lite_testkit::drive_faults::{Op, Rule};
use s3lite_types::cmd::{InsufficientWriteQuorum, ObjectInfo, ObjectLocked};
use s3lite_types::reloc::replication::ReplicateDecision;
use std::sync::Arc;

#[tokio::test(flavor = "multi_thread")]
async fn a_metadata_evaluation_that_fails_refuses_the_delete_and_one_that_replicates_marks_the_marker() {
    let cluster = Cluster::start("odc-metadata", 1).await;
    cluster.put_version(0, "o", crate::fixture::V1, 100).await;
    let set = set_of(&cluster, 0);

    let (failing, seen) = metadata_gate(ReplicateDecision::default(), Some("the metadata cannot be evaluated"));
    let refused = set.delete_object(BUCKET, "o", ObjectOptions { versioned: true, eval_metadata_fn: Some(failing), ..Default::default() }).await.expect_err("the callback failed");
    assert!(format!("{refused:#}").contains("the metadata cannot be evaluated"), "{refused:#}");
    assert_eq!(seen.lock().len(), 1);
    assert!(cluster.info("o", "").await.is_ok(), "no marker was added");

    let (replicating, seen) = metadata_gate(replication_to("arn:test:replication::1:target"), None);
    let deleted = set.delete_object(BUCKET, "o", ObjectOptions { versioned: true, eval_metadata_fn: Some(replicating), ..Default::default() }).await.expect("the delete");
    assert!(deleted.delete_marker, "{deleted:?}");
    assert!(deleted.replication_decision.contains("arn:test:replication::1:target"), "the marker carries the decision to replicate: {:?}", deleted.replication_decision);
    assert_eq!(seen.lock()[0].failure, Failure::Absent);
    assert!(cluster.info("o", "").await.is_err(), "the marker hides the object");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_retention_check_of_an_unaddressed_delete_judges_the_null_version_and_not_the_newer_latest_one() {
    let cluster = Cluster::start("odc-null-view", 1).await;
    let null = cluster.put_null(0, "o", 300).await;
    let latest = cluster.put_version(0, "o", V1, 100).await;
    assert_ne!(null.size, latest.size, "the two versions can be told apart by their size");
    let set = set_of(&cluster, 0);
    let suspended = |gate| ObjectOptions { version_suspended: true, eval_retention_bypass_fn: Some(gate), ..Default::default() };

    let (refusing, judged) = retention_gate(true);
    let refused = set.delete_object(BUCKET, "o", suspended(refusing)).await.expect_err("the null version is protected");
    assert!(is_a::<ObjectLocked>(&refused), "{refused:#}");
    assert_eq!(judged.lock().len(), 1);
    assert_eq!(judged.lock()[0].info.size, null.size, "the check saw the null version, not the version on top of it");
    assert_eq!(judged.lock()[0].failure, Failure::Absent);
    assert_eq!(cluster.info("o", "").await.expect("latest").version_id, V1, "nothing changed");

    let (allowing, judged) = retention_gate(false);
    let deleted = set.delete_object(BUCKET, "o", suspended(allowing)).await.expect("the delete");
    assert!(deleted.delete_marker, "a suspended bucket replaces the null version with a marker: {deleted:?}");
    assert_eq!(judged.lock()[0].info.size, null.size);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_retention_check_of_an_unaddressed_delete_sees_an_absent_null_version_as_the_error_of_the_lookup() {
    let cluster = Cluster::start("odc-null-absent", 1).await;
    cluster.put_version(0, "o", V1, 100).await;
    let set = set_of(&cluster, 0);
    let (gate, judged) = retention_gate(false);

    set.delete_object(BUCKET, "o", ObjectOptions { version_suspended: true, eval_retention_bypass_fn: Some(gate), ..Default::default() }).await.expect("nothing protects an absent null version");

    let judged = judged.lock();
    assert_eq!(judged.len(), 1);
    assert_eq!(judged[0].failure, Failure::NotFound, "the version the delete replaces is not there");
    assert!(judged[0].info.name.is_empty());
}

/// A metadata callback that makes every drive refuse the read of a version from now on: it runs after the lookup of the delete.
fn breaking_reads(cluster: &Cluster) -> EvalMetadataFn {
    let faults = cluster.faults.clone();
    Arc::new(move |info: ObjectInfo, _failure| {
        let faults = faults.clone();
        Box::pin(async move {
            for drive in 0..DRIVES {
                faults.inject(Rule::failing(Op::ReadVersion, drive));
            }
            (info, ReplicateDecision::default(), None)
        })
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_delete_that_must_not_overwrite_a_locked_version_is_refused_when_the_null_version_cannot_be_read() {
    let cluster = Cluster::start("odc-null-unreadable", 1).await;
    cluster.put_null(0, "o", 300).await;
    cluster.put_version(0, "o", V1, 100).await;
    let set = set_of(&cluster, 0);

    let refused = set.delete_object(BUCKET, "o", ObjectOptions { version_suspended: true, refuse_locked_overwrite: true, eval_metadata_fn: Some(breaking_reads(&cluster)), ..Default::default() }).await.expect_err("the protection of the null version cannot be read");

    assert!(is_a::<InsufficientWriteQuorum>(&refused), "{refused:#}");
    cluster.faults.clear();
    assert_eq!(cluster.info("o", "").await.expect("latest").version_id, V1, "nothing changed");
    assert!(cluster.holds(0, "o", "null").await, "the null version stays");
}
