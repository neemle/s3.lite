//! The lookup a replica guard makes before it compares a single byte: a version the set does not hold
//! needs no comparison, and any other lookup failure is reported instead of passing for absence.

use crate::object_version_revision_tests::object_info;
use crate::replica_content::{IncomingReplica, ReplicaContentOpenFn};
use crate::restore_generation_tests::{drive, erasure_set, erasure_set_with_version, missing_version};
use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use std::sync::atomic::{AtomicUsize, Ordering};

const NAMED: &str = "11111111-1111-4111-8111-111111111111";

/// An opener of the replica content that counts how often the guard asked for it.
fn counted_opener(reads: Arc<AtomicUsize>) -> ReplicaContentOpenFn {
    Arc::new(move || {
        reads.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move { Err(anyhow!("the guard must decide before any content is read")) })
    })
}

/// The guard of one replica over `set`, with how often it opened the incoming content.
async fn guard(set: &ErasureObjects, incoming: ObjectInfo) -> (Result<()>, usize) {
    guard_at(set, "photos", "reports/monthly", incoming).await
}

fn replica(version_id: &str) -> ObjectInfo {
    ObjectInfo { bucket: "photos".into(), name: "reports/monthly".into(), version_id: version_id.into(), ..Default::default() }
}

#[tokio::test]
async fn a_replica_of_a_version_no_drive_holds_is_accepted_without_reading_content() {
    let set = erasure_set((0..4).map(|_| missing_version()).collect());

    let (outcome, reads) = guard(&set, replica("")).await;
    outcome.expect("the null version is simply absent, so there is no protected data to defend");
    assert_eq!(reads, 0, "an absent version is never opened");

    let (outcome, reads) = guard(&set, replica(NAMED)).await;
    outcome.expect("a named version no drive holds is absent in the same way");
    assert_eq!(reads, 0, "a missing version is never opened");
}

#[tokio::test]
async fn a_replica_of_a_delete_marker_is_accepted_as_an_absent_version() {
    let mut stored = object_info();
    stored.deleted = true;
    let set = erasure_set_with_version(&stored);

    let mut incoming = replica(&stored.version_id);
    incoming.bucket = "reports".into();
    incoming.name = "report.csv".into();
    let (outcome, reads) = guard(&set, incoming).await;

    outcome.expect("a marker is not protected content, so the replica that repeats it is accepted");
    assert_eq!(reads, 0, "the marker is answered from the lookup alone");
}

#[tokio::test]
async fn a_lookup_that_failed_for_another_reason_is_reported_instead_of_being_taken_for_absence() {
    let broken: Vec<Option<Arc<dyn StorageAPI>>> = (0..4)
        .map(|_| Some(Arc::new(drive::MetadataDrive::new(Err(StorageError::CorruptedBackend))) as Arc<dyn StorageAPI>))
        .collect();
    let set = erasure_set(broken);

    let (outcome, reads) = guard(&set, replica("")).await;
    let error = outcome.err().expect("a drive that refused the lookup did not say the version is absent");

    assert!(s3lite_errkit::has(&error, &StorageError::CorruptedBackend), "the lookup failure reaches the caller as it is: {error:#}");
    assert_eq!(reads, 0, "the guard reports the failure instead of opening content");
}

/// The guard of one replica at an explicit address, with how often it opened the incoming content.
async fn guard_at(set: &ErasureObjects, bucket: &str, object: &str, incoming: ObjectInfo) -> (Result<()>, usize) {
    let reads = Arc::new(AtomicUsize::new(0));
    let outcome = set
        .guard_replica_content(
            &Ctx::background(),
            IncomingReplica { bucket: bucket.into(), object: object.into(), info: incoming, open_content: counted_opener(reads.clone()) },
        )
        .await;
    (outcome, reads.load(Ordering::SeqCst))
}

#[tokio::test]
async fn a_replica_that_repeats_a_null_delete_marker_is_answered_by_the_lookup_alone() {
    let mut marker = object_info();
    marker.version_id.clear();
    marker.deleted = true;
    let set = erasure_set_with_version(&marker);

    let mut incoming = replica("");
    incoming.bucket = "reports".into();
    incoming.name = "report.csv".into();
    let (outcome, reads) = guard_at(&set, "reports", "report.csv", incoming).await;

    outcome.expect("the marker answers the lookup, so there is no protected content left to compare");
    assert_eq!(reads, 0, "the marker is answered from the lookup alone");
}
