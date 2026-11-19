//! A bulk delete of versions that several pools hold copies of: each object is judged on what the pools hold, and its
//! newest copy goes last.
use crate::fixture::{BUCKET, Cluster, DRIVES, V1, V2};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_testkit::drive_faults::{DriveHook, Op, Rule};
use s3lite_types::cmd::InsufficientWriteQuorum;
use std::sync::Arc;
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete, ObjectV};

fn item(name: &str, version_id: &str) -> ObjectToDelete {
    ObjectToDelete { object_v: ObjectV { object_name: name.to_string(), version_id: version_id.to_string() }, ..Default::default() }
}

async fn delete_all(cluster: &Cluster, items: Vec<ObjectToDelete>, options: ObjectOptions) -> (Vec<DeletedObject>, Vec<Option<anyhow::Error>>) {
    cluster.objects().delete_objects(&Ctx::background(), BUCKET, items, options).await
}

fn versioned() -> ObjectOptions {
    ObjectOptions { versioned: true, ..Default::default() }
}

/// Spoils the entry of the object on the drives of the pool, so that the pool cannot read it.
fn corrupt_entry(cluster: &Cluster, pool: usize, object: &str, drives: usize) {
    for path in &cluster.drive_paths()[pool * DRIVES..pool * DRIVES + drives] {
        std::fs::write(std::path::Path::new(path).join(BUCKET).join(object).join("xl.meta"), b"not an entry").expect("corrupted entry");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_batch_removes_the_versions_that_the_pools_hold_and_reports_each_object_in_its_place() {
    let cluster = Cluster::start("cons-batch-versions", 2).await;
    cluster.put_version(0, "a", V1, 300).await;
    cluster.put_version(1, "a", V1, 100).await;
    cluster.put_version(1, "b", V1, 100).await;
    cluster.put_version(0, "a", V2, 50).await;

    let items = vec![item("a", V1), item("b", V1), item("c", V1), item("a", V2)];
    let (deleted, errs) = delete_all(&cluster, items, versioned()).await;

    assert!(errs.iter().all(Option::is_none), "{errs:?}");
    let named: Vec<(&str, &str)> = deleted.iter().map(|object| (object.object_name.as_str(), object.version_id.as_str())).collect();
    assert_eq!(named, [("a", V1), ("b", V1), ("c", V1), ("a", V2)]);
    for (pool, object, version) in [(0, "a", V1), (1, "a", V1), (1, "b", V1), (0, "a", V2)] {
        assert!(!cluster.holds(pool, object, version).await, "{object} {version} in pool {pool}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_version_that_is_asked_for_twice_in_one_batch_is_deleted_once_without_an_error() {
    let cluster = Cluster::start("cons-batch-twice", 2).await;
    cluster.put_version(0, "a", V1, 300).await;
    cluster.put_version(1, "a", V1, 100).await;

    let (deleted, errs) = delete_all(&cluster, vec![item("a", V1), item("a", V1)], versioned()).await;

    assert!(errs.iter().all(Option::is_none), "{errs:?}");
    assert_eq!(deleted.len(), 2);
    assert!(!cluster.holds(0, "a", V1).await && !cluster.holds(1, "a", V1).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn without_versioning_a_batch_removes_the_object_from_every_pool_that_holds_it() {
    let cluster = Cluster::start("cons-batch-null", 2).await;
    cluster.put_null(0, "n", 300).await;
    cluster.put_null(1, "n", 100).await;
    cluster.put_null(1, "only-second", 100).await;

    let (deleted, errs) = delete_all(&cluster, vec![item("n", ""), item("only-second", "")], ObjectOptions::default()).await;

    assert!(errs.iter().all(Option::is_none), "{errs:?}");
    assert_eq!(deleted.len(), 2);
    assert!(!cluster.holds(0, "n", "").await && !cluster.holds(1, "n", "").await && !cluster.holds(1, "only-second", "").await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_batch_that_deletes_a_marker_by_its_version_uncovers_the_version_below_it() {
    let cluster = Cluster::start("cons-batch-marker", 2).await;
    cluster.put_version(0, "o", V1, 300).await;
    cluster.put_version(1, "o", V2, 200).await;
    let marker = cluster.marker_in(1, "o", 100).await;
    assert!(cluster.info("o", "").await.is_err(), "the marker hides the object");

    let (deleted, errs) = delete_all(&cluster, vec![item("o", &marker.version_id)], versioned()).await;

    assert!(errs[0].is_none(), "{errs:?}");
    assert_eq!(deleted[0].version_id, marker.version_id);
    assert_eq!(cluster.info("o", "").await.expect("the object is visible again").version_id, V2);
}

#[tokio::test(flavor = "multi_thread")]
async fn objects_that_a_pool_cannot_read_fail_with_a_write_quorum_error_and_keep_their_identity() {
    let cluster = Cluster::start("cons-batch-unreadable", 2).await;
    cluster.put_version(0, "bad", V1, 300).await;
    cluster.put_version(1, "other", V1, 100).await;
    // Three of the four drives of the first pool cannot read: no read quorum.
    for drive in 0..3 {
        cluster.faults.inject(Rule::failing(Op::ReadVersion, drive));
    }
    let mut unreadable = item("bad", V1);
    unreadable.delete_marker_replication_status = "arn:target:one=PENDING;".to_string();

    let (deleted, errs) = delete_all(&cluster, vec![unreadable, item("other", V1)], versioned()).await;

    for error in &errs {
        let error = error.as_ref().expect("a pool that cannot be read cannot vouch for the absence of a copy");
        assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(error).is_some(), "{error:#}");
    }
    assert_eq!((deleted[0].object_name.as_str(), deleted[0].version_id.as_str()), ("bad", V1));
    assert_eq!(deleted[0].replication_state.replication_status_internal, "arn:target:one=PENDING;");
    assert!(!deleted[0].found);

    cluster.faults.clear();
    assert!(cluster.holds(0, "bad", V1).await && cluster.holds(1, "other", V1).await, "nothing was deleted");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_object_whose_entry_is_unreadable_on_every_drive_fails_with_the_error_of_the_read() {
    let cluster = Cluster::start("cons-batch-corrupt", 2).await;
    cluster.put_version(0, "bad", V1, 300).await;
    cluster.put_version(1, "good", V1, 100).await;
    corrupt_entry(&cluster, 0, "bad", DRIVES);

    let (_, errs) = delete_all(&cluster, vec![item("bad", V1), item("good", V1)], versioned()).await;

    assert!(errs[0].is_some());
    assert!(errs[1].is_none(), "{errs:?}");
}

/// A rule that spoils the entry of the object on the drive right after the drive has answered the next read of it, as a
/// drive that fails between the lookup and the delete does.
fn spoil_after_lookup(cluster: &Cluster, drive: usize, object: &str) -> Rule {
    let path = std::path::Path::new(&cluster.drive_paths()[drive]).join(BUCKET).join(object).join("xl.meta");
    let hook: DriveHook = Arc::new(move |_drive| {
        let path = path.clone();
        Box::pin(async move { std::fs::write(&path, b"not an entry").expect("spoiled entry") })
    });
    Rule::answering_late(Op::ReadVersion, drive, hook)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pool_that_fails_the_delete_of_an_older_copy_leaves_the_newest_copy_in_place() {
    let cluster = Cluster::start("cons-batch-cleanup", 2).await;
    cluster.put_version(0, "a", V1, 100).await;
    cluster.put_version(1, "a", V1, 300).await;
    for drive in DRIVES..DRIVES + 3 {
        cluster.faults.inject(spoil_after_lookup(&cluster, drive, "a"));
    }

    let (_, errs) = delete_all(&cluster, vec![item("a", V1)], versioned()).await;

    assert!(errs[0].is_some(), "the cleanup of the older copy failed");
    assert!(cluster.holds(0, "a", V1).await, "the newest copy stays");
    assert!(cluster.info("a", V1).await.is_ok(), "the version still reads");
}

#[tokio::test(flavor = "multi_thread")]
async fn when_several_pools_fail_the_delete_of_their_older_copies_the_object_reports_one_error_and_keeps_the_newest_copy() {
    let cluster = Cluster::start("cons-batch-two_pools_that_both_fail", 3).await;
    cluster.put_version(0, "a", V1, 100).await;
    cluster.put_version(1, "a", V1, 300).await;
    cluster.put_version(2, "a", V1, 300).await;
    for drive in DRIVES..DRIVES * 3 {
        if drive % DRIVES < 3 {
            cluster.faults.inject(spoil_after_lookup(&cluster, drive, "a"));
        }
    }

    let (_, errs) = delete_all(&cluster, vec![item("a", V1)], versioned()).await;

    assert!(errs[0].is_some(), "the cleanup of the older copies failed");
    assert!(cluster.holds(0, "a", V1).await, "the newest copy stays");
}
