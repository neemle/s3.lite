//! What the pools layer answers about a name across its pools: which pool holds which copy, what a write
//! condition is judged against, and whether a data movement may still retire the copy it moved.
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::erasure_server_pool::tier_fixture_tests::*;
use crate::prelude::*;
use crate::*;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use std::sync::Mutex;

const V_ABSENT: &str = "11111111-1111-4111-8111-111111111111";
const FIRST: &[u8] = b"the bytes of the first pool";
const SECOND: &[u8] = b"the bytes of the second pool, which is longer";

fn at(secs: i64) -> s3lite_time::Timestamp {
    s3lite_time::Timestamp::from_secs_nanos(secs, 0)
}

/// The write of a mover: one pool receives a copy of the name at a known time.
async fn write_in_pool(pools: &ErasureServerPools, pool: usize, bytes: &[u8], options: ObjectOptions) -> ObjectInfo {
    let mut body = body_of(bytes);
    pools.server_pools[pool].put_object(ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, options).await.unwrap()
}

async fn write_at(pools: &ErasureServerPools, pool: usize, bytes: &[u8], secs: i64) -> ObjectInfo {
    write_in_pool(pools, pool, bytes, ObjectOptions { m_time: at(secs), ..Default::default() }).await
}

/// The version a data movement walk saw in its source pool.
fn walked_version(version_id: &str, secs: i64, size: i64) -> FileInfo {
    FileInfo { version_id: version_id.to_string(), mod_time: at(secs), size, deleted: false, ..Default::default() }
}

fn moved<'a>(source: usize, versions: &'a [FileInfo]) -> MovedVersions<'a> {
    MovedVersions { object: ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), source, versions }
}

/// The write condition of a caller: it records the size of the version it judged and answers `decides`.
fn condition(decides: bool, seen: Arc<Mutex<Vec<i64>>>) -> CheckPreconditionFn {
    Arc::new(move |info: ObjectInfo| -> BoxFuture<'static, bool> {
        seen.lock().unwrap().push(info.size);
        Box::pin(async move { decides })
    })
}

fn sizes(seen: &Arc<Mutex<Vec<i64>>>) -> Vec<i64> {
    seen.lock().unwrap().clone()
}

async fn copies_of(pools: &ErasureServerPools, version_id: &str) -> Vec<PoolObjInfo> {
    match pools.copies_of_version(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), version_id).await.unwrap() {
        Some(copies) => copies,
        None => panic!("no pool holds the version {version_id}"),
    }
}

/// The resolver of an accepted data movement of the name.
async fn movement_resolver(pools: &ErasureServerPools, options: ObjectOptions) -> GetObjectInfoFn {
    match pools.check_data_movement_copies(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, options).await {
        Ok(resolver) => resolver,
        Err(err) => panic!("the move of the version is accepted: {err:#}"),
    }
}

/// The refusal of a data movement of the name.
async fn movement_failure(pools: &ErasureServerPools, options: ObjectOptions) -> Error {
    match pools.check_data_movement_copies(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, options).await {
        Ok(_) => panic!("the move of the version was accepted"),
        Err(err) => err,
    }
}

/// The refusal of a lookup of the copies of a name.
async fn pool_infos_failure(pools: &ErasureServerPools, bucket: &str, object: &str, options: ObjectOptions) -> Error {
    match pools.object_pool_infos(&Ctx::background(), bucket, object, options).await {
        Ok(copies) => panic!("the lookup of {object} answered {} copies", copies.len()),
        Err(err) => err,
    }
}

/// What the resolver of an accepted move answers for a name.
async fn answered(resolver: &GetObjectInfoFn, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
    resolver(Ctx::background(), WRITABLE_BUCKET.to_string(), object.to_string(), options).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_pool_that_holds_the_name_gives_a_copy_ordered_by_their_time() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    write_at(&pools, 1, SECOND, 1_700_000_100).await;

    let copies = pools.object_pool_infos(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, Default::default()).await.unwrap();
    assert_eq!(copies.iter().map(|copy| copy.index).collect::<Vec<usize>>(), [1, 0], "the newest copy of the name reads first");
    assert_eq!(copies[0].obj_info.size, SECOND.len() as i64, "the copy that reads first is the one the reads answer with");
    assert_eq!(copies[1].obj_info.size, FIRST.len() as i64);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pool_that_does_not_hold_the_name_gives_no_copy() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;

    let copies = pools.object_pool_infos(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, Default::default()).await.unwrap();
    assert_eq!(copies.len(), 1, "the pool that never saw the name is not a copy");
    assert_eq!(copies[0].index, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_name_no_pool_holds_is_answered_as_absent() {
    let (pools, _) = writable_pools(2, 4);

    let err = pool_infos_failure(&pools, WRITABLE_BUCKET, "never/written", Default::default()).await;
    assert!(is_err_object_not_found(&err), "no pool holds the name: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_no_pool_holds_is_answered_as_that_version_being_absent() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;

    let err = pool_infos_failure(&pools, WRITABLE_BUCKET, WRITABLE_OBJECT, ObjectOptions { version_id: "no-such-version".to_string(), ..Default::default() }).await;
    assert!(is_err_version_not_found(&err), "the name is held, the version is not: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pool_that_cannot_answer_the_read_ends_the_lookup_with_its_error() {
    let (pools, _) = configured_writable_pools(2, 4, |pool, _, drive| {
        if pool == 1 {
            drive.go_offline();
        }
    });
    write_at(&pools, 0, FIRST, 1_700_000_000).await;

    let err = pool_infos_failure(&pools, WRITABLE_BUCKET, WRITABLE_OBJECT, Default::default()).await;
    assert!(!is_err_object_not_found(&err), "a pool that cannot read may hold a newer copy: it is not absence: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_marker_a_pool_holds_is_a_copy_although_its_read_refuses_the_name() {
    let (pools, _) = writable_pools(1, 4);
    write_in_pool(&pools, 0, FIRST, ObjectOptions { versioned: true, ..Default::default() }).await;
    pools.server_pools[0].delete_object(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, ObjectOptions { versioned: true, ..Default::default() }).await.unwrap();

    let copies = pools.object_pool_infos(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, ObjectOptions { versioned: true, ..Default::default() }).await.unwrap();
    assert_eq!(copies.len(), 1, "the marker of the pool is a copy of the name");
    assert!(copies[0].obj_info.delete_marker, "and it says that it is a marker");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_condition_of_a_write_is_judged_on_the_newest_copy_across_the_pools() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    write_at(&pools, 1, SECOND, 1_700_000_100).await;
    let seen = Arc::new(Mutex::new(Vec::new()));

    let options = ObjectOptions { check_precond_fn: Some(condition(true, seen.clone())), ..Default::default() };
    let err = pools.check_current_preconditions(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, &options).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, PreConditionFailed>(&err).is_some(), "a condition that accepts the version refuses the write: {err:#}");
    assert_eq!(sizes(&seen), vec![SECOND.len() as i64], "the condition judged the copy the reads answer with, not the stale one");

    let seen = Arc::new(Mutex::new(Vec::new()));
    let options = ObjectOptions { check_precond_fn: Some(condition(false, seen.clone())), ..Default::default() };
    pools.check_current_preconditions(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, &options).await.expect("a condition that refuses the version lets the write through");
    assert_eq!(sizes(&seen), vec![SECOND.len() as i64]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_marker_that_is_current_reads_as_an_absent_key_to_the_condition() {
    let (pools, _) = writable_pools(1, 4);
    write_in_pool(&pools, 0, FIRST, ObjectOptions { versioned: true, ..Default::default() }).await;
    pools.server_pools[0].delete_object(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, ObjectOptions { versioned: true, ..Default::default() }).await.unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));

    let options = ObjectOptions { versioned: true, check_precond_fn: Some(condition(true, seen.clone())), ..Default::default() };
    pools.check_current_preconditions(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, &options).await.expect("a caller that did not ask for If-Match may write over a current marker");
    assert!(sizes(&seen).is_empty(), "the marker is absence, so there is no current version to judge");

    let options = ObjectOptions { versioned: true, has_if_match: true, check_precond_fn: Some(condition(true, seen.clone())), ..Default::default() };
    let err = pools.check_current_preconditions(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, &options).await.unwrap_err();
    assert!(is_err_object_not_found(&err), "If-Match against a current marker fails as an absent key: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_absent_name_refuses_the_condition_of_a_caller_that_asked_for_if_match() {
    let (pools, _) = writable_pools(1, 4);
    let seen = Arc::new(Mutex::new(Vec::new()));

    let options = ObjectOptions { check_precond_fn: Some(condition(true, seen.clone())), ..Default::default() };
    pools.check_current_preconditions(&Ctx::background(), WRITABLE_BUCKET, "never/written", &options).await.expect("a write of a new key is not refused by a condition it cannot be judged against");

    let options = ObjectOptions { has_if_match: true, check_precond_fn: Some(condition(true, seen.clone())), ..Default::default() };
    let err = pools.check_current_preconditions(&Ctx::background(), WRITABLE_BUCKET, "never/written", &options).await.unwrap_err();
    assert!(is_err_object_not_found(&err), "If-Match requires the key the pools do not hold: {err:#}");
    assert!(sizes(&seen).is_empty(), "neither answer judged a version");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pool_that_cannot_be_read_stops_the_condition_before_it_is_judged() {
    let (pools, _) = configured_writable_pools(2, 4, |pool, _, drive| {
        if pool == 1 {
            drive.go_offline();
        }
    });
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    let seen = Arc::new(Mutex::new(Vec::new()));

    let options = ObjectOptions { check_precond_fn: Some(condition(false, seen.clone())), ..Default::default() };
    let err = pools.check_current_preconditions(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, &options).await.unwrap_err();
    assert!(!is_err_object_not_found(&err), "the dark pool is not absence: {err:#}");
    assert!(sizes(&seen).is_empty(), "the condition is not judged while a pool cannot answer");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_copies_of_a_version_are_none_when_no_pool_holds_it() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;

    assert_eq!(copies_of(&pools, NULL_VERSION_ID).await.len(), 1, "the version of an unversioned write is the null one");
    assert!(pools.copies_of_version(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), "no-such-version").await.unwrap().is_none(), "a version no pool holds is absence, not an error");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_move_that_carries_no_time_refuses_to_move_the_version() {
    let (pools, _) = writable_pools(1, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;

    let err = movement_failure(&pools, ObjectOptions { no_lock: true, src_pool_idx: 0, ..Default::default() }).await;
    assert!(s3lite_errkit::has(&err, &RequestError::InvalidArgument), "the set layer would stamp the moved copy as the newest one: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_resolver_of_a_move_answers_from_the_copies_the_walk_saw() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;

    let resolver = movement_resolver(&pools, ObjectOptions { m_time: at(1_700_000_000), no_lock: true, src_pool_idx: 0, ..Default::default() }).await;
    let info = answered(&resolver, WRITABLE_OBJECT, ObjectOptions { version_id: NULL_VERSION_ID.to_string(), ..Default::default() }).await.expect("the snapshot holds the version");
    assert_eq!(info.size, FIRST.len() as i64, "the set layer is served the copy the move checked, not a fresh read");

    match answered(&resolver, "another/object", Default::default()).await {
        Ok(info) => panic!("the snapshot answered a name it is not about: {}", info.name),
        Err(err) => assert!(is_err_object_not_found(&err) || is_err_version_not_found(&err), "a name the snapshot is not about is read from the pools, which do not hold it: {err:#}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_snapshot_is_not_the_answer_for_another_bucket_or_another_version_of_the_name() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    let resolver = movement_resolver(&pools, ObjectOptions { m_time: at(1_700_000_000), no_lock: true, src_pool_idx: 0, ..Default::default() }).await;

    let elsewhere = resolver(Ctx::background(), "another-bucket".to_string(), WRITABLE_OBJECT.to_string(), ObjectOptions { version_id: NULL_VERSION_ID.to_string(), ..Default::default() }).await;
    let other_version = answered(&resolver, WRITABLE_OBJECT, ObjectOptions { version_id: V_ABSENT.to_string(), ..Default::default() }).await;

    assert!(elsewhere.is_err(), "the snapshot is about the bucket of the move");
    let err = other_version.err().expect("the snapshot is about the version of the move");
    assert!(is_err_version_not_found(&err), "{err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_move_takes_the_read_lock_when_the_caller_holds_none() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;

    let resolver = movement_resolver(&pools, ObjectOptions { m_time: at(1_700_000_000), src_pool_idx: 0, ..Default::default() }).await;
    let info = answered(&resolver, WRITABLE_OBJECT, Default::default()).await.expect("the snapshot holds the version");
    assert_eq!(info.size, FIRST.len() as i64, "a caller that named no version is answered the null version of the snapshot");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_move_is_refused_while_another_pool_holds_a_newer_copy() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    write_at(&pools, 1, SECOND, 1_700_000_100).await;

    let err = movement_failure(&pools, ObjectOptions { m_time: at(1_700_000_000), no_lock: true, src_pool_idx: 0, ..Default::default() }).await;
    assert!(s3lite_errkit::find::<_, DataMovementOverwriteErr>(&err).is_some(), "reads answer the newer copy, so the move must stop: {err:#}");
    assert_eq!(s3lite_errkit::find::<_, DataMovementOverwriteErr>(&err).unwrap().bucket, WRITABLE_BUCKET, "the refusal names the object the move skipped");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_move_is_refused_when_the_source_copy_is_no_longer_the_one_the_walk_saw() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;

    let err = movement_failure(&pools, ObjectOptions { m_time: at(1_700_000_500), no_lock: true, src_pool_idx: 0, ..Default::default() }).await;
    assert!(s3lite_errkit::find::<_, VersionNotFound>(&err).is_some(), "the snapshot the walker opened was purged or replaced: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_move_is_refused_when_a_tie_reads_answer_another_pool() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    write_at(&pools, 1, SECOND, 1_700_000_000).await;

    let err = movement_failure(&pools, ObjectOptions { m_time: at(1_700_000_000), no_lock: true, src_pool_idx: 1, ..Default::default() }).await;
    assert!(s3lite_errkit::find::<_, DataMovementOverwriteErr>(&err).is_some(), "the same time on two pools is won by the pool reads answer, and it is not the source: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_expiry_of_no_version_needs_no_lifecycle_at_all() {
    let (pools, _) = writable_pools(1, 4);

    pools.apply_migration_expiry(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), 0, &[]).await.expect("nothing expired, nothing to apply");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_expiry_of_a_bucket_without_a_lifecycle_rule_is_refused() {
    let (pools, _) = writable_pools(1, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    let expired = [MigrationExpiredVersion { version: walked_version("", 1_700_000_000, FIRST.len() as i64), ..Default::default() }];

    let err = pools.apply_migration_expiry(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), 0, &expired).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, PreConditionFailed>(&err).is_some(), "the rule the expiry was queued under cannot be read again: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cancelled_call_retires_nothing() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    write_at(&pools, 1, SECOND, 1_700_000_100).await;
    let versions = [walked_version("", 1_700_000_000, FIRST.len() as i64)];
    let ctx = Ctx::background().child();
    ctx.cancel();

    let err = pools.retire_moved_versions(&ctx, moved(0, &versions), &[]).await.unwrap_err();
    assert!(err.to_string().contains("canceled"), "the walk that ended retires nothing: {err:#}");
    let err = pools.remove_moved_versions(&ctx, moved(0, &versions), &[]).await.unwrap_err();
    assert!(err.to_string().contains("canceled"), "and it reports the end of the walk, not the count");
    assert_eq!(copies_of(&pools, NULL_VERSION_ID).await.len(), 2, "both copies are where they were");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_walk_that_moved_no_version_of_the_name_retires_nothing() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;

    pools.retire_moved_versions(&Ctx::background(), moved(0, &[]), &[]).await.expect("there is no source version to retire");
    assert_eq!(copies_of(&pools, NULL_VERSION_ID).await.len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_source_version_a_move_left_behind_is_retired_once_another_pool_preserves_it() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    write_at(&pools, 1, SECOND, 1_700_000_100).await;
    let versions = [walked_version("", 1_700_000_000, FIRST.len() as i64)];

    pools.retire_versions_locked(&Ctx::background(), moved(0, &versions), &[]).await.expect("another pool preserves the read result of the version");
    let copies = copies_of(&pools, NULL_VERSION_ID).await;
    assert_eq!(copies.iter().map(|copy| copy.index).collect::<Vec<usize>>(), [1], "only the source copy was retired");
    assert_eq!(copies[0].obj_info.size, SECOND.len() as i64, "the copy the move wrote is the one that stays");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_source_version_that_changed_since_the_walk_is_not_retired() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    write_at(&pools, 1, SECOND, 1_700_000_100).await;
    let versions = [walked_version("", 1_699_999_999, FIRST.len() as i64)];

    let err = pools.retire_versions_locked(&Ctx::background(), moved(0, &versions), &[]).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, PreConditionFailed>(&err).is_some(), "the source no longer holds what the walk saw: {err:#}");
    assert_eq!(copies_of(&pools, NULL_VERSION_ID).await.len(), 2, "nothing was retired");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_the_source_pool_no_longer_holds_is_not_retired() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    let versions = [walked_version("no-such-version", 1_700_000_000, FIRST.len() as i64)];

    pools.retire_versions_locked(&Ctx::background(), moved(0, &versions), &[]).await.expect("a client deleted that version before the cleanup");
    assert_eq!(copies_of(&pools, NULL_VERSION_ID).await.len(), 1, "the copy the walk did see stays for the next walk");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_no_other_pool_preserves_keeps_its_source() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    let versions = [walked_version("", 1_700_000_000, FIRST.len() as i64)];

    let err = pools.retire_versions_locked(&Ctx::background(), moved(0, &versions), &[]).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, PreConditionFailed>(&err).is_some(), "the move is not finished until another pool reads the same result: {err:#}");
    assert_eq!(copies_of(&pools, NULL_VERSION_ID).await.len(), 1, "the only copy of the version is kept");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_the_lifecycle_owns_is_left_to_the_expiry_path() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    write_at(&pools, 1, SECOND, 1_700_000_100).await;
    let version = walked_version("", 1_700_000_000, FIRST.len() as i64);
    let versions = [version.clone()];
    let expired = [MigrationExpiredVersion { version, ..Default::default() }];

    pools.retire_versions_locked(&Ctx::background(), moved(0, &versions), &expired).await.expect("the expiry path owns that version, not the move");
    assert_eq!(copies_of(&pools, NULL_VERSION_ID).await.len(), 2, "the source stays until the ordinary expiry deleted it");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_cleanup_of_a_move_counts_the_source_versions_that_are_gone_from_its_drives() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    write_at(&pools, 1, SECOND, 1_700_000_100).await;
    let versions = [walked_version("", 1_700_000_000, FIRST.len() as i64)];

    let removed = pools.remove_moved_versions(&Ctx::background(), moved(0, &versions), &[]).await.unwrap();
    assert_eq!(removed, 1, "the source version the move left is gone from the drives of its pool");
    assert_eq!(copies_of(&pools, NULL_VERSION_ID).await.len(), 1);
}

/// The wait a call makes for a lock another writer holds, cut to a tenth of a second.
fn impatient(pools: &ErasureServerPools) {
    pools.deps.operation_timeout.timeout.store(std::time::Duration::from_millis(100).as_nanos() as i64, std::sync::atomic::Ordering::SeqCst);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_move_is_refused_while_another_writer_holds_the_name_for_longer_than_the_move_waits() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    let held = pools.new_ns_lock(WRITABLE_BUCKET, &[WRITABLE_OBJECT]);
    let holder = held.get_lock(&Ctx::background(), &pools.deps.operation_timeout).await.expect("nobody holds the name yet");
    impatient(&pools);

    let err = movement_failure(&pools, ObjectOptions { m_time: at(1_700_000_000), src_pool_idx: 0, ..Default::default() }).await;

    held.unlock_exclusive(holder);
    assert!(!s3lite_ctx::is_canceled(&err), "the move timed out on the lock, the request did not end: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_move_of_a_name_no_pool_holds_anymore_is_answered_as_a_version_that_is_gone() {
    let (pools, _) = writable_pools(2, 4);

    let err = movement_failure(&pools, ObjectOptions { m_time: at(1_700_000_000), src_pool_idx: 0, ..Default::default() }).await;

    assert!(is_err_version_not_found(&err), "a client deleted the version the walk saw: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_move_over_a_pool_that_cannot_be_read_is_refused_with_the_failure_of_that_pool() {
    let (pools, _) = configured_writable_pools(2, 4, |pool, _, drive| {
        if pool == 1 {
            drive.go_offline();
        }
    });
    write_at(&pools, 0, FIRST, 1_700_000_000).await;

    let err = movement_failure(&pools, ObjectOptions { m_time: at(1_700_000_000), src_pool_idx: 0, no_lock: true, ..Default::default() }).await;

    assert!(!is_err_version_not_found(&err) && !is_err_object_not_found(&err), "a pool that cannot read may hold a newer copy: it is not absence: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_walk_whose_source_version_changed_ends_the_cleanup_with_that_refusal_after_it_counted_what_is_gone() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    write_at(&pools, 1, SECOND, 1_700_000_100).await;
    let versions = [walked_version("", 1_699_999_999, FIRST.len() as i64)];

    let err = pools.remove_moved_versions(&Ctx::background(), moved(0, &versions), &[]).await.unwrap_err();

    assert!(s3lite_errkit::find::<_, PreConditionFailed>(&err).is_some(), "the refusal of the retire is the answer of the cleanup: {err:#}");
    assert_eq!(copies_of(&pools, NULL_VERSION_ID).await.len(), 2, "nothing was retired");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_cleanup_of_a_version_the_lifecycle_owns_in_a_bucket_without_a_rule_is_refused_before_the_source_is_touched() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    write_at(&pools, 1, SECOND, 1_700_000_100).await;
    let version = walked_version("", 1_700_000_000, FIRST.len() as i64);
    let versions = [version.clone()];
    let expired = [MigrationExpiredVersion { version, ..Default::default() }];
    pools.deps.buckets.bucket_metadata_sys.set(WRITABLE_BUCKET, BucketMetadata { name: WRITABLE_BUCKET.into(), created: at(1_700_000_000), ..Default::default() });

    let err = pools.retire_moved_versions(&Ctx::background(), moved(0, &versions), &expired).await.unwrap_err();

    assert!(s3lite_errkit::find::<_, PreConditionFailed>(&err).is_some(), "an expiry that no rule of the bucket owns is refused: {err:#}");
    assert_eq!(copies_of(&pools, NULL_VERSION_ID).await.len(), 2, "nothing was retired");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_cleanup_of_a_name_another_writer_holds_for_longer_than_it_waits_retires_nothing() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    write_at(&pools, 1, SECOND, 1_700_000_100).await;
    let versions = [walked_version("", 1_700_000_000, FIRST.len() as i64)];
    let held = pools.new_ns_lock(WRITABLE_BUCKET, &[WRITABLE_OBJECT]);
    let holder = held.get_lock(&Ctx::background(), &pools.deps.operation_timeout).await.expect("nobody holds the name yet");
    impatient(&pools);

    let err = pools.retire_moved_versions(&Ctx::background(), moved(0, &versions), &[]).await.unwrap_err();

    held.unlock_exclusive(holder);
    assert!(!s3lite_ctx::is_canceled(&err), "the cleanup timed out on the lock, the walk did not end: {err:#}");
    assert_eq!(copies_of(&pools, NULL_VERSION_ID).await.len(), 2, "nothing was retired");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cleanup_over_a_pool_that_cannot_be_read_retires_nothing_and_fails_with_that_pool() {
    let (pools, _) = configured_writable_pools(2, 4, |pool, _, drive| {
        if pool == 1 {
            drive.go_offline();
        }
    });
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    let versions = [walked_version("", 1_700_000_000, FIRST.len() as i64)];

    let err = pools.retire_versions_locked(&Ctx::background(), moved(0, &versions), &[]).await.unwrap_err();

    assert!(!is_err_version_not_found(&err) && !is_err_object_not_found(&err), "a pool that cannot read is not absence: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_only_another_pool_holds_has_no_source_copy_to_retire() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 1, SECOND, 1_700_000_100).await;
    let versions = [walked_version("", 1_700_000_100, SECOND.len() as i64)];

    pools.retire_versions_locked(&Ctx::background(), moved(0, &versions), &[]).await.expect("the source pool holds nothing the walk could retire");

    let copies = copies_of(&pools, NULL_VERSION_ID).await;
    assert_eq!(copies.iter().map(|copy| copy.index).collect::<Vec<usize>>(), [1], "the copy of the other pool is untouched");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_source_that_is_now_a_marker_where_the_walk_saw_a_version_is_not_retired() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    write_at(&pools, 1, SECOND, 1_700_000_100).await;
    let versions = [FileInfo { deleted: true, ..walked_version("", 1_700_000_000, 0) }];

    let err = pools.retire_versions_locked(&Ctx::background(), moved(0, &versions), &[]).await.unwrap_err();

    assert!(s3lite_errkit::find::<_, PreConditionFailed>(&err).is_some(), "the source kind differs from what the walk saw: {err:#}");
    assert_eq!(copies_of(&pools, NULL_VERSION_ID).await.len(), 2, "nothing was retired");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_source_whose_drives_refuse_the_delete_keeps_the_version_and_fails_the_cleanup() {
    let (pools, _) = configured_writable_pools(2, 4, |pool, _, drive| {
        if pool == 0 {
            drive.delete_failures.lock().push_back(StorageError::FaultyDisk);
        }
    });
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    write_at(&pools, 1, SECOND, 1_700_000_100).await;
    let versions = [walked_version("", 1_700_000_000, FIRST.len() as i64)];

    let err = pools.retire_versions_locked(&Ctx::background(), moved(0, &versions), &[]).await.unwrap_err();

    assert!(!is_err_object_not_found(&err) && !is_err_version_not_found(&err), "the drives failed, the version is not gone: {err:#}");
    assert_eq!(copies_of(&pools, NULL_VERSION_ID).await.len(), 2, "the source still holds its copy");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_heal_takes_the_lock_of_the_name_across_pools_unless_the_caller_holds_it() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    let target = || HealTarget { object: ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), version_id: "" };
    let set = &pools.server_pools[0].sets[0];

    let (locked, error) = pools.heal_object_in_pool(&Ctx::background(), set, target(), Default::default()).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!((locked.bucket.as_str(), locked.object.as_str()), (WRITABLE_BUCKET, WRITABLE_OBJECT), "the heal reports the name it healed");

    let held = pools.new_ns_lock(WRITABLE_BUCKET, &[WRITABLE_OBJECT]);
    let holder = held.get_lock(&Ctx::background(), &pools.deps.operation_timeout).await.expect("nobody holds the name");
    let (unlocked, error) = pools.heal_object_in_pool(&Ctx::background(), set, target(), admin_types::HealOpts { no_lock: true, ..Default::default() }).await;
    assert!(error.is_none(), "a caller that holds the lock heals without taking it: {error:?}");
    assert_eq!(unlocked.object, WRITABLE_OBJECT);

    impatient(&pools);
    let (refused, error) = pools.heal_object_in_pool(&Ctx::background(), set, target(), Default::default()).await;
    held.unlock_exclusive(holder);
    assert!(error.is_some_and(|error| !s3lite_ctx::is_canceled(&error)), "the heal timed out on the lock the other writer holds");
    assert_eq!(refused.object, "", "a heal that never started reports no object");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_of_one_pool_heals_in_the_namespace_of_its_set_alone() {
    let (pools, _) = writable_pools(1, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;

    let (healed, error) = pools.heal_object_in_pool(&Ctx::background(), &pools.server_pools[0].sets[0], HealTarget { object: ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), version_id: "" }, Default::default()).await;

    assert!(error.is_none(), "{error:?}");
    assert_eq!(healed.object, WRITABLE_OBJECT);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_marker_read_by_its_version_is_a_copy_that_answers_the_method_it_does_not_allow() {
    let (pools, _) = writable_pools(2, 4);
    write_in_pool(&pools, 0, FIRST, ObjectOptions { versioned: true, ..Default::default() }).await;
    let marker = pools.server_pools[0].delete_object(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, ObjectOptions { versioned: true, ..Default::default() }).await.unwrap();

    let err = pools.replica_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, ObjectOptions { version_id: marker.version_id.clone(), ..Default::default() }).await.err().expect("a marker has no content to answer");

    assert!(is_err_method_not_allowed(&err), "{err:#}");
    assert!(s3lite_errkit::find::<_, MethodNotAllowed>(&err).is_some_and(|refused| refused.version_id == marker.version_id), "{err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_copies_of_an_unnamed_version_of_a_name_no_pool_holds_are_none() {
    let (pools, _) = writable_pools(2, 4);

    let copies = pools.copies_of_version(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, "nobody-wrote-this.txt"), "").await.expect("the absence of a name is no failure");

    assert!(copies.is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_source_version_the_drives_no_longer_have_is_retired_all_the_same() {
    for gone in [StorageError::FileNotFound, StorageError::FileVersionNotFound] {
        let (pools, _) = configured_writable_pools(2, 4, |pool, _, drive| {
            if pool == 0 {
                drive.delete_failures.lock().push_back(gone);
            }
        });
        write_at(&pools, 0, FIRST, 1_700_000_000).await;
        write_at(&pools, 1, SECOND, 1_700_000_100).await;
        let versions = [walked_version("", 1_700_000_000, FIRST.len() as i64)];

        pools.retire_versions_locked(&Ctx::background(), moved(0, &versions), &[]).await.expect("a version that is gone from the drives is deleted");

        assert_eq!(copies_of(&pools, NULL_VERSION_ID).await.len(), 2, "{gone:?}: the answer of the drives is all that was asked of them");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_replacing_write_whose_other_copies_cannot_be_read_back_fails_instead_of_retiring_blindly() {
    let (pools, _) = configured_writable_pools(2, 4, |_, _, drive| drive.named_version_read_failure = Some((WRITABLE_OBJECT.to_string(), StorageError::DiskFull)));
    let stored = write_at(&pools, 0, FIRST, 1_700_000_000).await;

    let err = pools.retire_replica_copies(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), 0, &stored).await.expect_err("the copies of the version cannot be read");

    assert!(s3lite_errkit::find::<_, StorageFull>(&err).is_some(), "{err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stale_copy_the_drives_no_longer_have_does_not_fail_the_retirement_of_the_replica() {
    for gone in [StorageError::FileNotFound, StorageError::FileVersionNotFound] {
        let (pools, _) = configured_writable_pools(2, 4, |pool, _, drive| {
            if pool == 1 {
                drive.delete_failures.lock().push_back(gone);
            }
        });
        let stored = write_at(&pools, 0, FIRST, 1_700_000_000).await;
        write_at(&pools, 1, SECOND, 1_700_000_100).await;

        pools.retire_replica_copies(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), 0, &stored).await.expect("a copy that is gone from the drives is retired");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_purge_of_a_version_whose_copies_cannot_be_read_ends_with_that_failure() {
    let (pools, _) = configured_writable_pools(2, 4, |_, _, drive| drive.named_version_read_failure = Some((WRITABLE_OBJECT.to_string(), StorageError::DiskFull)));
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    let purge = ObjectOptions { version_id: "11111111-1111-4111-8111-111111111111".to_string(), ..Default::default() };

    let err = pools.delete_object_reconciled(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, purge).await.err().expect("the copies cannot be read");

    assert!(s3lite_errkit::find::<_, StorageFull>(&err).is_some(), "{err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_copy_a_replica_retires_that_names_the_tier_object_of_the_one_it_keeps_goes_alone() {
    let (pools, _) = writable_pools(2, 4);
    let tier = install_tier_services(&pools);
    let written = tiered_version_held_by_both_pools(&pools, FIRST).await;

    pools.retire_replica_copies(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), 1, &written).await.expect("the copy of the first pool is retired");

    let at_version = ObjectOptions { versioned: true, version_id: written.version_id.clone(), ..Default::default() };
    let gone = pools.server_pools[0].get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, at_version.clone()).await.err().expect("the first pool no longer holds the version");
    assert!(is_err_version_not_found(&gone) || is_err_object_not_found(&gone), "{gone:#}");
    let kept = pools.server_pools[1].get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, at_version).await.expect("the pool that keeps the version still holds it");
    assert_eq!(kept.transitioned_object.tier, TIER_NAME);
    assert_eq!(tier.uploads().len(), 1, "the object of the tier is still there for the copy that stays");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_purge_of_a_tiered_version_two_pools_hold_takes_the_second_copy_that_names_the_object_of_the_first_without_its_tier_object() {
    let (pools, _) = writable_pools(2, 4);
    let tier = install_tier_services(&pools);
    let written = tiered_version_held_by_both_pools(&pools, FIRST).await;
    let purge = ObjectOptions { version_id: written.version_id.clone(), ..Default::default() };

    pools.delete_object_reconciled(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, purge).await.expect("the version is purged from both pools");

    for pool in 0..2 {
        let gone = pools.server_pools[pool].get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, ObjectOptions { versioned: true, version_id: written.version_id.clone(), ..Default::default() }).await.err().expect("the pool no longer holds the version");
        assert!(is_err_version_not_found(&gone) || is_err_object_not_found(&gone), "pool {pool}: {gone:#}");
    }
    assert_eq!(tier.uploads().len(), 1, "the tier object is dropped by the ownership scan, not by the purge of a copy");
}
