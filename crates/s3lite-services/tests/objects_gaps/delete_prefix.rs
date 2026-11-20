//! The delete of a prefix of one erasure set: the directory goes at once, and an expiry of all versions must first prove on the
//! drives that the object still qualifies.
use crate::bed::{DAY, EXPIRE_ALL_VERSIONS, break_reads, heal_queue, is_a, set_of};
use crate::fixture::{BUCKET, Cluster, V1, V2};
use s3lite_ports::cmd::{ExpirationOptions, ObjectOptions};
use s3lite_services::cmd::LifecycleError;
use s3lite_types::cmd::{InsufficientWriteQuorum, ObjectNotFound};

fn prefix_expiry() -> ObjectOptions {
    ObjectOptions { delete_prefix: true, versioned: true, expiration: ExpirationOptions { expire: true, ..Default::default() }, ..Default::default() }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_delete_of_a_prefix_removes_the_directory_of_the_object_with_all_its_versions() {
    let cluster = Cluster::start("odp-plain", 1).await;
    cluster.put_version(0, "dir", V1, 100).await;
    cluster.put_version(0, "dir", V2, 50).await;
    cluster.put_version(0, "other", V1, 50).await;
    let set = set_of(&cluster, 0);

    let deleted = set.delete_object(BUCKET, "dir", ObjectOptions { delete_prefix: true, ..Default::default() }).await.expect("the prefix");

    assert!(deleted.name.is_empty(), "a delete of a prefix names no object: {deleted:?}");
    assert!(!cluster.has_entry(0, "dir"), "no drive keeps the directory");
    assert!(cluster.has_entry(0, "other"), "another object stays");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_expiry_of_all_versions_deletes_the_directory_of_an_object_that_the_rules_still_select() {
    let cluster = Cluster::start("odp-qualifies", 1).await;
    cluster.set_lifecycle(EXPIRE_ALL_VERSIONS).await;
    cluster.put_version(0, "old", V1, 5 * DAY).await;
    cluster.put_version(0, "old", V2, 3 * DAY).await;
    let set = set_of(&cluster, 0);

    set.delete_object(BUCKET, "old", prefix_expiry()).await.expect("the object is older than the rule says");

    assert!(!cluster.has_entry(0, "old"));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_expiry_of_all_versions_is_refused_for_an_object_that_was_written_again_since_the_scan() {
    let cluster = Cluster::start("odp-rewritten", 1).await;
    cluster.set_lifecycle(EXPIRE_ALL_VERSIONS).await;
    cluster.put_version(0, "new", V1, 10).await;
    let set = set_of(&cluster, 0);

    let refused = set.delete_object(BUCKET, "new", prefix_expiry()).await.expect_err("the latest version is younger than the rule");

    assert!(is_a::<LifecycleError>(&refused), "{refused:#}");
    assert!(cluster.has_entry(0, "new"), "nothing was removed");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_expiry_of_all_versions_of_an_object_that_is_not_there_is_an_absent_object_and_a_delete_marker_is_expired() {
    let cluster = Cluster::start("odp-absent", 1).await;
    cluster.set_lifecycle(EXPIRE_ALL_VERSIONS).await;
    cluster.put_version(0, "hidden", V1, 5 * DAY).await;
    cluster.marker_in(0, "hidden", 3 * DAY).await;
    let set = set_of(&cluster, 0);

    let absent = set.delete_object(BUCKET, "ghost", prefix_expiry()).await.expect_err("no such object");
    assert!(is_a::<ObjectNotFound>(&absent), "{absent:#}");

    set.delete_object(BUCKET, "hidden", prefix_expiry()).await.expect("the latest version is a delete marker: the lookup answers with its info and the expiry goes on");
    assert!(!cluster.has_entry(0, "hidden"));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_expiry_of_all_versions_that_cannot_read_the_object_stops_and_queues_the_heal() {
    let cluster = Cluster::start("odp-no-quorum", 1).await;
    cluster.set_lifecycle(EXPIRE_ALL_VERSIONS).await;
    cluster.put_version(0, "old", V1, 5 * DAY).await;
    let set = set_of(&cluster, 0);
    let queued = heal_queue(set.deps.heal);
    break_reads(&cluster, 0);

    let refused = set.delete_object(BUCKET, "old", prefix_expiry()).await.expect_err("the read quorum is missing");

    assert!(is_a::<InsufficientWriteQuorum>(&refused), "a read quorum failure is no proof for a delete: {refused:#}");
    assert!(queued.lock().iter().any(|operation| operation.object == "old"), "the object is queued for the heal");
    assert!(cluster.has_entry(0, "old"), "nothing was removed");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_expiry_of_all_versions_on_a_bucket_without_rules_is_refused_before_anything_is_read() {
    let cluster = Cluster::start("odp-no-rules", 1).await;
    cluster.put_version(0, "old", V1, 5 * DAY).await;
    let set = set_of(&cluster, 0);

    let refused = set.delete_object(BUCKET, "old", prefix_expiry()).await.expect_err("no rule");

    assert!(is_a::<LifecycleError>(&refused), "{refused:#}");
    assert!(cluster.has_entry(0, "old"));
}
