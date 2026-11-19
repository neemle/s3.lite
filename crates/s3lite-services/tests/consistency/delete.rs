//! A delete of one version that several pools hold copies of: every copy goes, the newest one last.
use crate::fixture::{Cluster, V1, V2, V3, delete_of, precondition};
use s3lite_ports::cmd::ObjectOptions;
use s3lite_testkit::drive_faults::{Op, Rule};
use s3lite_types::cmd::{InsufficientWriteQuorum, PreConditionFailed, VersionNotFound};

#[tokio::test(flavor = "multi_thread")]
async fn a_version_that_two_pools_hold_is_removed_from_both_and_the_other_versions_stay() {
    let cluster = Cluster::start("cons-version-both", 2).await;
    cluster.put_version(0, "o", V1, 300).await;
    cluster.put_version(1, "o", V1, 200).await;
    cluster.put_version(0, "o", V2, 100).await;

    let deleted = cluster.delete("o", delete_of(V1)).await.expect("the delete");

    assert_eq!(deleted.name, "o");
    assert!(!cluster.holds(0, "o", V1).await);
    assert!(!cluster.holds(1, "o", V1).await);
    assert!(cluster.holds(0, "o", V2).await, "the other version stays");
    assert_eq!(cluster.info("o", "").await.expect("latest").version_id, V2);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unversioned_object_that_two_pools_hold_is_removed_from_both() {
    let cluster = Cluster::start("cons-null-both", 2).await;
    cluster.put_null(0, "o", 200).await;
    cluster.put_null(1, "o", 100).await;
    let (check, _) = precondition(false);

    let deleted = cluster.delete("o", ObjectOptions { check_precond_fn: Some(check), ..Default::default() }).await.expect("the delete");

    assert_eq!(deleted.name, "o");
    assert!(!cluster.holds(0, "o", "").await);
    assert!(!cluster.holds(1, "o", "").await);
    assert!(cluster.info("o", "").await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_condition_is_evaluated_once_against_the_newest_copy_and_a_failed_one_deletes_nothing() {
    let cluster = Cluster::start("cons-condition", 2).await;
    cluster.put_version(0, "o", V1, 300).await;
    let newest = cluster.put_version(1, "o", V1, 100).await;

    let (failing, seen) = precondition(true);
    let error = cluster.delete("o", ObjectOptions { check_precond_fn: Some(failing), ..delete_of(V1) }).await.expect_err("the condition fails");
    assert!(s3lite_errkit::find::<_, PreConditionFailed>(&error).is_some(), "{error:#}");
    assert_eq!(seen.lock().len(), 1, "evaluated once, not once per pool");
    assert_eq!(seen.lock()[0].mod_time, newest.mod_time, "against the newest copy");
    assert!(cluster.holds(0, "o", V1).await && cluster.holds(1, "o", V1).await, "no copy is removed");

    let (holding, seen) = precondition(false);
    cluster.delete("o", ObjectOptions { check_precond_fn: Some(holding), ..delete_of(V1) }).await.expect("the condition holds");
    assert_eq!(seen.lock().len(), 1);
    assert!(!cluster.holds(0, "o", V1).await && !cluster.holds(1, "o", V1).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unqualified_delete_of_a_versioned_object_adds_one_marker_in_the_pool_of_the_newest_copy() {
    let cluster = Cluster::start("cons-marker", 2).await;
    cluster.put_version(0, "o", V1, 300).await;
    cluster.put_version(1, "o", V2, 100).await;
    let (check, _) = precondition(false);

    let deleted = cluster.delete("o", ObjectOptions { versioned: true, check_precond_fn: Some(check), ..Default::default() }).await.expect("the delete");

    assert!(deleted.delete_marker, "a marker, not a removal");
    let latest = cluster.info("o", "").await.expect_err("the marker hides the object");
    assert!(s3lite_errkit::find::<_, s3lite_types::cmd::MethodNotAllowed>(&latest).is_some() || s3lite_errkit::find::<_, s3lite_types::cmd::ObjectNotFound>(&latest).is_some(), "{latest:#}");
    // The older versions are history: both are still there, and the marker is in the pool of the newest copy only.
    assert!(cluster.holds(0, "o", V1).await && cluster.holds(1, "o", V2).await);
    assert!(cluster.get_in(0, "o", "").await.is_ok(), "the first pool keeps its latest version");
    assert!(cluster.get_in(1, "o", "").await.is_err(), "the second pool has the marker on top");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_delete_that_cannot_clean_up_the_older_copy_keeps_the_newest_one() {
    let cluster = Cluster::start("cons-cleanup-fails", 2).await;
    cluster.put_version(0, "o", V1, 100).await;
    cluster.put_version(1, "o", V1, 300).await;
    cluster.break_pool(1, Op::DeleteVersion);

    cluster.delete("o", delete_of(V1)).await.expect_err("the older copy cannot be removed");
    assert!(cluster.holds(0, "o", V1).await, "the newest copy stays, so the version does not read as an older copy");
    assert!(cluster.info("o", V1).await.is_ok());

    cluster.faults.clear();
    cluster.delete("o", delete_of(V1)).await.expect("the retry");
    assert!(!cluster.holds(0, "o", V1).await && !cluster.holds(1, "o", V1).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_purge_asks_every_pool_without_the_version_whether_it_really_is_absent() {
    let cluster = Cluster::start("cons-purge-verify", 2).await;
    cluster.put_version(0, "o", V1, 100).await;
    cluster.put_version(0, "baseline", V1, 100).await;

    // Reads of a drive of the second pool: the lookup of the version, then the proof that the pool is without it.
    let reads = cluster.calls_during(5, Op::ReadVersion, cluster.delete("baseline", delete_of(V1))).await;
    assert!(reads >= 2, "{reads}");
    assert!(!cluster.holds(0, "baseline", V1).await);

    // Three of the four drives of that pool fail only the proof: the pool cannot show that it holds no copy.
    for drive in 5..8 {
        cluster.faults.inject(Rule::failing(Op::ReadVersion, drive).after(reads - 1));
    }
    let error = cluster.delete("o", delete_of(V1)).await.expect_err("an unproven absence");
    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(&error).is_some(), "{error:#}");
    assert!(cluster.holds(0, "o", V1).await, "nothing is removed from the pool that holds it");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_purge_of_a_version_that_no_pool_holds_is_a_not_found_unless_a_pool_cannot_prove_it() {
    let cluster = Cluster::start("cons-purge-absent", 2).await;
    cluster.put_version(0, "o", V1, 100).await;

    let error = cluster.delete("o", delete_of(V3)).await.expect_err("no such version");
    assert!(s3lite_errkit::find::<_, VersionNotFound>(&error).is_some(), "{error:#}");

    // Reads of a drive of the second pool: the lookup of the version, then the proof that it is absent.
    let reads = cluster.calls_during(5, Op::ReadVersion, cluster.delete("o", delete_of(V2))).await;
    for drive in 5..8 {
        cluster.faults.inject(Rule::failing(Op::ReadVersion, drive).after(reads - 1));
    }
    let error = cluster.delete("o", delete_of(V2)).await.expect_err("an unproven absence");
    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(&error).is_some(), "{error:#}");
    assert!(cluster.holds(0, "o", V1).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_delete_of_an_object_that_was_never_written_is_a_not_found_whatever_the_options() {
    let cluster = Cluster::start("cons-never-written", 2).await;
    cluster.put_version(0, "other", V1, 100).await;
    let (check, _) = precondition(false);

    // A purge of a version of an object that no pool knows.
    let error = cluster.delete("never-written", delete_of(V1)).await.expect_err("no such object");
    assert!(s3lite_errkit::find::<_, VersionNotFound>(&error).is_some() || s3lite_errkit::find::<_, s3lite_types::cmd::ObjectNotFound>(&error).is_some(), "{error:#}");

    // A conditional delete of the object, and a delete of its null version, are no purges.
    let error = cluster.delete("never-written", ObjectOptions { check_precond_fn: Some(check), ..Default::default() }).await.expect_err("no such object");
    assert!(s3lite_errkit::find::<_, s3lite_types::cmd::ObjectNotFound>(&error).is_some(), "{error:#}");
    let error = cluster.delete("never-written", delete_of("null")).await.expect_err("no such object");
    assert!(s3lite_errkit::find::<_, VersionNotFound>(&error).is_some() || s3lite_errkit::find::<_, s3lite_types::cmd::ObjectNotFound>(&error).is_some(), "{error:#}");
}
