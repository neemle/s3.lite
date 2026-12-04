//! The metadata update and the retirement of replica copies across the pools of a node: the name a marker hides, the
//! name no pool holds, the pool that refuses the update, the copy that cannot be retired, and the purge of a version
//! the drives cannot prove absent.
use crate::erasure_server_pool::pool_drive_tests::TestDrive;
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::*;
use s3lite_ctx::Ctx;

const BODY: &[u8] = b"the bytes a client wrote";
const V_ABSENT: &str = "11111111-1111-4111-8111-111111111111";
const NOTE: &str = "x-amz-meta-note";

fn at(secs: i64) -> s3lite_time::Timestamp {
    s3lite_time::Timestamp::from_secs_nanos(secs, 0)
}

async fn write_into_pool(pools: &ErasureServerPools, pool: usize, secs: i64) -> ObjectInfo {
    let mut body = body_of(BODY);
    pools.server_pools[pool].put_object(ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, ObjectOptions { m_time: at(secs), ..Default::default() }).await.unwrap()
}

/// The options of a caller that adds one note to the metadata of the version it names.
fn noting(note: &'static str) -> ObjectOptions {
    let mut options = ObjectOptions { m_time: at(1_700_000_500), ..Default::default() };
    options.set_eval_metadata_fn(eval_metadata_fn_sync(move |info: &mut ObjectInfo, _| {
        info.user_defined.insert(NOTE.to_string(), note.to_string());
        (ReplicateDecision::default(), None)
    }));
    options
}

/// The options of a caller whose callback refuses the update.
fn refusing() -> ObjectOptions {
    let mut options = ObjectOptions::default();
    options.set_eval_metadata_fn(eval_metadata_fn_sync(|_: &mut ObjectInfo, _| (ReplicateDecision::default(), Some(anyhow::anyhow!("the caller refuses the update")))));
    options
}

async fn note_in_pool(pools: &ErasureServerPools, pool: usize) -> Option<String> {
    let info = pools.server_pools[pool].get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, Default::default()).await.unwrap();
    info.user_defined.get(NOTE).cloned()
}

/// Two of the four drives of the first pool cannot read the name: they answer that the drive is gone.
fn half_of_the_first_pool_cannot_read(pool: usize, disk: usize, drive: &mut TestDrive) {
    if pool == 0 && disk < 2 {
        drive.raw_read_failure = Some((WRITABLE_OBJECT.to_string(), StorageError::DiskNotFound));
        drive.version_read_failure = Some((WRITABLE_OBJECT.to_string(), StorageError::DiskNotFound));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_metadata_of_a_name_a_marker_hides_is_not_updated() {
    let (pools, _) = writable_pools(2, 4);
    let pools: &ErasureServerPools = &pools;
    let mut body = body_of(BODY);
    let versioned = ObjectOptions { versioned: true, ..Default::default() };
    pools.put_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, versioned.clone()).await.unwrap();
    ErasureServerPools::delete_object(pools, &Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, versioned).await.expect("a delete of a versioned name leaves a marker");

    let by_lookup = pools.metadata_pool_infos(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, Default::default()).await.err().expect("the latest version is a marker");
    let by_update = pools.update_pool_metadata(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, noting("blue")).await.expect_err("a marker has no metadata to update");

    for failure in [by_lookup, by_update] {
        assert!(is_err_method_not_allowed(&failure), "{failure:#}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_metadata_update_of_a_name_no_pool_holds_or_of_a_caller_that_refuses_it_changes_nothing() {
    let (pools, _) = writable_pools(2, 4);

    let absent = pools.update_pool_metadata(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, noting("blue")).await.expect_err("no pool holds the name");
    assert!(is_err_object_not_found(&absent), "{absent:#}");

    write_into_pool(&pools, 0, 1_700_000_000).await;
    let refused = pools.update_pool_metadata(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, refusing()).await.expect_err("the callback of the caller refuses");
    assert!(format!("{refused:#}").contains("the caller refuses the update"), "{refused:#}");
    assert_eq!(note_in_pool(&pools, 0).await, None, "the refused update wrote nothing");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_metadata_update_of_a_name_two_pools_hold_reaches_both_copies_and_answers_the_first() {
    let (pools, _) = writable_pools(2, 4);
    write_into_pool(&pools, 0, 1_700_000_000).await;
    write_into_pool(&pools, 1, 1_700_000_100).await;

    let primary = pools.update_pool_metadata(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, noting("blue")).await.expect("both copies take the note");

    assert_eq!(primary.user_defined.get(NOTE).map(String::as_str), Some("blue"), "the answer is the copy the lookup ranked first");
    assert_eq!((note_in_pool(&pools, 0).await.as_deref(), note_in_pool(&pools, 1).await.as_deref()), (Some("blue"), Some("blue")), "every pool that holds the name keeps the note");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pool_whose_drives_refuse_the_metadata_ends_the_update_with_their_failure() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool(&pools, 0, 1_700_000_000).await;
    write_into_pool(&pools, 1, 1_700_000_100).await;
    for drive in &drives[4..] {
        drive.refuse_metadata_writes(StorageError::DiskFull);
    }

    let failure = pools.update_pool_metadata(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, noting("blue")).await.expect_err("the second pool cannot take the note");

    assert!(!is_err_object_not_found(&failure), "{failure:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_copies_of_a_replica_are_retired_in_every_pool_but_the_one_that_keeps_it() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool(&pools, 0, 1_700_000_000).await;
    let stored = write_into_pool(&pools, 1, 1_700_000_100).await;

    pools.retire_replica_copies(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), 1, &stored).await.expect("the older copy is retired");

    assert!(!drives[..4].iter().any(|drive| drive.holds_object(WRITABLE_BUCKET, WRITABLE_OBJECT)), "the pool that does not keep the replica no longer holds it");
    assert!(drives[4..].iter().any(|drive| drive.holds_object(WRITABLE_BUCKET, WRITABLE_OBJECT)), "the pool that keeps the replica still holds it");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_replica_the_pool_that_should_keep_it_does_not_hold_retires_nothing() {
    let (pools, drives) = writable_pools(2, 4);
    let stored = write_into_pool(&pools, 0, 1_700_000_000).await;

    let failure = pools.retire_replica_copies(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), 1, &stored).await.expect_err("the pool that keeps the replica does not hold it");

    assert!(is_err_version_not_found(&failure), "{failure:#}");
    assert!(drives[..4].iter().any(|drive| drive.holds_object(WRITABLE_BUCKET, WRITABLE_OBJECT)), "the only copy was not retired");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stale_copy_whose_drives_refuse_the_delete_fails_the_retirement_instead_of_hiding_behind_a_success() {
    let (pools, drives) = configured_writable_pools(2, 4, |pool, _, drive| {
        if pool == 0 {
            drive.delete_failures.lock().push_back(StorageError::FaultyDisk);
        }
    });
    write_into_pool(&pools, 0, 1_700_000_000).await;
    let stored = write_into_pool(&pools, 1, 1_700_000_100).await;

    let failure = pools.retire_replica_copies(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), 1, &stored).await.expect_err("the stale copy cannot be deleted");

    assert!(!is_err_object_not_found(&failure) && !is_err_version_not_found(&failure), "{failure:#}");
    assert!(drives[..4].iter().any(|drive| drive.holds_object(WRITABLE_BUCKET, WRITABLE_OBJECT)), "the stale copy is still on its drives");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_purge_of_a_version_the_lookup_found_absent_is_refused_when_the_drives_cannot_prove_it_absent() {
    let (pools, _) = configured_writable_pools(2, 4, half_of_the_first_pool_cannot_read);
    let purge = ObjectOptions { version_id: V_ABSENT.to_string(), ..Default::default() };
    assert!(purge.is_version_purge(), "the options ask for the purge of one version");

    let reconciled = pools.delete_object_reconciled(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, purge.clone()).await.expect_err("the first pool cannot confirm the version is gone");
    let delete = ErasureServerPools::delete_object(&pools, &Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, purge).await.expect_err("the first pool cannot confirm the version is gone");

    for failure in [reconciled, delete] {
        assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(&failure).is_some(), "{failure:#}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_tags_of_an_older_copy_whose_revision_no_clock_reads_are_cleared_by_the_update_of_the_metadata() {
    let (pools, _) = writable_pools(2, 4);
    let stale = ObjectOptions {
        m_time: at(1_700_000_000),
        user_defined: [("X-Amz-Tagging".to_string(), "a=1".to_string()), (tagging_timestamp_key(), "not a time".to_string())].into_iter().collect(),
        ..Default::default()
    };
    let mut body = body_of(BODY);
    pools.server_pools[0].put_object(ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, stale).await.unwrap();
    write_into_pool(&pools, 1, 1_700_000_100).await;
    let before = pools.server_pools[0].get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, Default::default()).await.unwrap();
    assert_eq!(before.user_tags, "a=1", "the older copy carries tags the newer one does not");

    pools.update_pool_metadata(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, noting("blue")).await.expect("both copies take the note");

    let after = pools.server_pools[0].get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, Default::default()).await.unwrap();
    assert!(after.user_tags.is_empty(), "the tags of the revision nobody can date are not kept over the newer copy: {:?}", after.user_tags);
    assert!(after.user_defined.get(&tagging_timestamp_key()).is_none_or(|stamp| stamp.is_empty()), "the revision stamp is cleared with them");
    assert_eq!(note_in_pool(&pools, 0).await.as_deref(), Some("blue"));
}
