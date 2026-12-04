//! The delete of one name from the pools that hold it: the purge handed to the administration, the
//! prefix taken from every pool, the marker that hides a name already hidden, the pool a replication
//! delete chooses, the version no pool holds, and the condition a conditional delete judges before
//! it removes anything.
use crate::erasure_server_pool::pool_drive_tests::TestDrive;
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::prelude::*;
use crate::*;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use std::sync::{Arc, Mutex};

const BODY: &[u8] = b"the bytes a client wrote";
/// One version id no drive of the node holds: the object layer reads and writes versions by a uuid.
const V_ABSENT: &str = "11111111-1111-4111-8111-111111111111";

/// The write of one object through the pools layer, as a client of an unversioned bucket does it.
async fn write(pools: &ErasureServerPools, object: &str) -> ObjectInfo {
    let mut body = body_of(BODY);
    pools.put_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, object), &mut body, Default::default()).await.unwrap()
}

/// The same write into one named pool, as the pools layer writes when a pool receives a copy.
async fn write_into_pool(pools: &ErasureServerPools, pool: usize, object: &str, options: ObjectOptions) -> ObjectInfo {
    let mut body = body_of(BODY);
    pools.server_pools[pool].put_object(ObjectRef::new(WRITABLE_BUCKET, object), &mut body, options).await.unwrap()
}

/// The options of a caller of a versioned bucket: the flag the S3 layer sets from the bucket metadata.
fn versioned() -> ObjectOptions {
    ObjectOptions { versioned: true, ..Default::default() }
}

/// The options of a caller of a versioned bucket that addresses one version of a name.
fn at_version(version_id: &str) -> ObjectOptions {
    ObjectOptions { versioned: true, version_id: version_id.to_string(), ..Default::default() }
}

/// Whether any drive of any pool still holds a version of the name.
fn anywhere_holds(drives: &[Arc<TestDrive>], object: &str) -> bool {
    drives.iter().any(|drive| drive.holds_object(WRITABLE_BUCKET, object))
}

/// The delete of one name through the pools layer, as the S3 layer of a node does it.
async fn delete(pools: &ErasureServerPools, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
    pools.delete_object(&Ctx::background(), WRITABLE_BUCKET, object, options).await
}

/// The refusal of a delete, taken out of the answer without asking the object to be printable.
fn refused(answer: Result<ObjectInfo>) -> Error {
    match answer {
        Ok(info) => panic!("the delete was answered with {info:?} although it had to be refused"),
        Err(err) => err,
    }
}

/// The versions of a name the node answers, as the S3 layer of a client reads them.
async fn versions_of(pools: &ErasureServerPools, object: &str) -> Vec<ObjectInfo> {
    let args = ListVersionsArgs { bucket: WRITABLE_BUCKET, prefix: object, marker: "", version_marker: "", delimiter: "", max_keys: 100 };
    pools.list_object_versions(&Ctx::background(), args).await.expect("the versions of the name").objects
}

/// The If-Match condition of a delete: it answers `answers` and records the version it judged.
fn condition(answers: bool, seen: Arc<Mutex<Vec<String>>>) -> CheckPreconditionFn {
    Arc::new(move |info: ObjectInfo| -> BoxFuture<'static, bool> {
        seen.lock().unwrap().push(format!("{}:{}", info.name, info.version_id));
        Box::pin(async move { answers })
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_purge_of_every_version_is_handed_to_the_administration_that_reads_the_history() {
    let (pools, drives) = writable_pools(1, 4);
    write(&pools, WRITABLE_OBJECT).await;

    let err = refused(delete(&pools, WRITABLE_OBJECT, ObjectOptions { delete_all_versions: true, expiration: ExpirationOptions { expire: true, ..Default::default() }, ..Default::default() }).await);

    assert!(format!("{err}").contains("administration"), "the pools layer does not walk the history of a purge itself: {err}");
    assert!(anywhere_holds(&drives, WRITABLE_OBJECT), "a purge the pools layer hands away leaves every version where it was");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_of_a_name_a_marker_already_hides_answers_that_marker_and_writes_no_other() {
    let (pools, _) = writable_pools(1, 4);
    write(&pools, WRITABLE_OBJECT).await;
    let marker = delete(&pools, WRITABLE_OBJECT, versioned()).await.expect("the delete of a versioned bucket hides the name");
    assert!(marker.delete_marker, "the first delete leaves a marker over the name");

    let again = delete(&pools, WRITABLE_OBJECT, versioned()).await.expect("a delete of a hidden name is answered, not refused");

    assert_eq!(again.version_id, marker.version_id, "the second delete answers the marker that is already there: {again:?}");
    let listed = versions_of(&pools, WRITABLE_OBJECT).await;
    assert_eq!(listed.iter().filter(|entry| entry.delete_marker).count(), 1, "hiding a hidden name leaves exactly one marker, not a second one: {listed:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_of_a_prefix_takes_every_name_under_it_from_every_pool_of_the_node() {
    let (pools, drives) = writable_pools(2, 4);
    write(&pools, "trash/one.txt").await;
    write(&pools, "trash/two.txt").await;

    let answer = delete(&pools, "trash", ObjectOptions { delete_prefix: true, ..Default::default() }).await.expect("the delete of a prefix is answered, not refused");

    assert_eq!(answer.name, "", "the delete of a prefix answers no object of its own: {answer:?}");
    assert!(!anywhere_holds(&drives, "trash/one.txt"), "the first name under the prefix is gone from every drive of every pool");
    assert!(!anywhere_holds(&drives, "trash/two.txt"), "the second name under the prefix is gone as well");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_of_a_prefix_named_with_its_trailing_slash_takes_the_same_names() {
    let (pools, drives) = writable_pools(2, 4);
    write(&pools, "trash/one.txt").await;
    write(&pools, "trash/two.txt").await;
    write(&pools, "keep/three.txt").await;

    let answer = delete(&pools, "trash/", ObjectOptions { delete_prefix: true, ..Default::default() }).await.expect("the delete of a prefix named with its slash is answered, not refused");

    assert_eq!(answer.name, "", "the delete of a prefix answers no object of its own: {answer:?}");
    assert!(!anywhere_holds(&drives, "trash/one.txt"), "a drive is asked for the directory with its slash kept, and on a real drive that names the very same directory");
    assert!(!anywhere_holds(&drives, "trash/two.txt"), "everything under the named directory leaves the drives with it");
    assert!(anywhere_holds(&drives, "keep/three.txt"), "a name outside the named directory stays on the drives");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_replication_delete_takes_the_copy_of_the_pool_that_holds_the_name() {
    let (pools, drives) = writable_pools(2, 4);
    write(&pools, WRITABLE_OBJECT).await;

    let deleted = delete(&pools, WRITABLE_OBJECT, ObjectOptions { replication_request: true, ..Default::default() }).await.expect("a replication delete removes the copy it addresses");

    assert_eq!(deleted.name, WRITABLE_OBJECT, "the answer names the object as the caller named it, not as the pools store it");
    assert!(!anywhere_holds(&drives, WRITABLE_OBJECT), "the copy of the pool that held the name is gone");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_of_a_version_no_pool_holds_answers_that_the_version_is_not_there() {
    let (pools, drives) = writable_pools(1, 4);
    let written = write_into_pool(&pools, 0, WRITABLE_OBJECT, versioned()).await;

    let err = refused(delete(&pools, WRITABLE_OBJECT, at_version(V_ABSENT)).await);

    assert!(s3lite_errkit::find::<_, VersionNotFound>(&err).is_some(), "a version the pools do not hold is answered as the missing version it is: {err:#}");
    assert!(anywhere_holds(&drives, WRITABLE_OBJECT), "the version the node does hold is left alone: {written:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_of_a_version_the_name_does_not_have_leaves_every_version_it_has() {
    let (pools, _) = writable_pools(1, 4);
    let first = write_into_pool(&pools, 0, WRITABLE_OBJECT, versioned()).await;
    let second = write_into_pool(&pools, 0, WRITABLE_OBJECT, versioned()).await;

    let err = refused(delete(&pools, WRITABLE_OBJECT, at_version(V_ABSENT)).await);

    assert!(s3lite_errkit::find::<_, VersionNotFound>(&err).is_some(), "the version the name lacks is answered as the missing version it is: {err:#}");
    let kept: Vec<String> = versions_of(&pools, WRITABLE_OBJECT).await.into_iter().map(|info| info.version_id).collect();
    assert_eq!(kept, [second.version_id.clone(), first.version_id.clone()], "both versions of the name are still there, newest first");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_that_cannot_read_the_name_over_the_drives_is_refused_as_a_write_quorum_loss() {
    let (pools, drives) = writable_pools(1, 4);
    write(&pools, WRITABLE_OBJECT).await;
    for drive in drives.iter().take(3) {
        drive.go_offline();
    }

    let err = refused(delete(&pools, WRITABLE_OBJECT, Default::default()).await);

    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(&err).is_some(), "a delete that cannot read the current version is refused as a quorum loss, not answered as a delete: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_conditional_delete_of_a_name_that_is_not_there_answers_a_missing_version_when_it_named_one() {
    let (pools, _) = writable_pools(1, 4);
    let judged = Arc::new(Mutex::new(Vec::new()));

    let err = refused(delete(&pools, WRITABLE_OBJECT, ObjectOptions { version_id: V_ABSENT.to_string(), check_precond_fn: Some(condition(true, judged.clone())), ..Default::default() }).await);

    assert!(s3lite_errkit::find::<_, VersionNotFound>(&err).is_some(), "a conditional delete that names a version is answered NoSuchVersion, not NoSuchKey: {err:#}");
    assert!(judged.lock().unwrap().is_empty(), "nothing is judged for a name the node never held");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_conditional_delete_whose_condition_answers_yes_removes_nothing() {
    let (pools, drives) = writable_pools(1, 4);
    write(&pools, WRITABLE_OBJECT).await;
    let judged = Arc::new(Mutex::new(Vec::new()));

    let err = refused(delete(&pools, WRITABLE_OBJECT, ObjectOptions { check_precond_fn: Some(condition(true, judged.clone())), ..Default::default() }).await);

    assert!(s3lite_errkit::find::<_, PreConditionFailed>(&err).is_some(), "a condition that answers yes is the 412 the caller is owed: {err:#}");
    assert_eq!(judged.lock().unwrap().len(), 1, "the condition was judged once, on the current version");
    assert!(anywhere_holds(&drives, WRITABLE_OBJECT), "a refused conditional delete leaves the name on the node");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_conditional_delete_of_one_version_judges_the_condition_on_that_version() {
    let (pools, drives) = writable_pools(1, 4);
    let written = write_into_pool(&pools, 0, WRITABLE_OBJECT, versioned()).await;
    let judged = Arc::new(Mutex::new(Vec::new()));

    let deleted = delete(&pools, WRITABLE_OBJECT, ObjectOptions { versioned: true, version_id: written.version_id.clone(), check_precond_fn: Some(condition(false, judged.clone())), ..Default::default() }).await.expect("a conditional delete of a version that matches removes it");

    assert_eq!(deleted.version_id, written.version_id, "the version the caller named is the version the answer names: {deleted:?}");
    assert_eq!(judged.lock().unwrap().as_slice(), [format!("{WRITABLE_OBJECT}:{}", written.version_id)].as_slice(), "the condition was judged on the addressed version, not on the latest one");
    assert!(!anywhere_holds(&drives, WRITABLE_OBJECT), "the version the condition accepted is gone");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_conditional_delete_of_a_version_that_is_a_marker_is_answered_the_precondition_failed() {
    let (pools, drives) = writable_pools(1, 4);
    write(&pools, WRITABLE_OBJECT).await;
    let marker = delete(&pools, WRITABLE_OBJECT, versioned()).await.expect("the delete of a versioned bucket leaves a marker");
    let judged = Arc::new(Mutex::new(Vec::new()));

    let err = refused(delete(&pools, WRITABLE_OBJECT, ObjectOptions { versioned: true, version_id: marker.version_id.clone(), check_precond_fn: Some(condition(true, judged.clone())), ..Default::default() }).await);

    assert!(s3lite_errkit::find::<_, PreConditionFailed>(&err).is_some(), "an If-Match over a marker version fails the condition instead of answering the method it does not allow: {err:#}");
    assert_eq!(judged.lock().unwrap().as_slice(), [format!("{WRITABLE_OBJECT}:{}", marker.version_id)].as_slice(), "the marker itself is the version the condition was judged on");
    assert!(anywhere_holds(&drives, WRITABLE_OBJECT), "a refused conditional delete leaves the marker where it was");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_expiry_the_lifecycle_of_the_bucket_no_longer_supports_is_refused_before_any_pool_is_asked() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool(&pools, 0, WRITABLE_OBJECT, versioned()).await;
    write_into_pool(&pools, 1, WRITABLE_OBJECT, versioned()).await;
    assert!(anywhere_holds(&drives, WRITABLE_OBJECT), "both pools hold a copy of the name before the expiry");

    let err = refused(delete(&pools, WRITABLE_OBJECT, ObjectOptions { versioned: true, expiration: ExpirationOptions { expire: true, ..Default::default() }, ..Default::default() }).await);

    assert!(format!("{err}").contains("lifecycle"), "an expiry the ILM rules of the bucket do not confirm is refused as the stale decision it is: {err:#}");
    assert!(anywhere_holds(&drives, WRITABLE_OBJECT), "a refused expiry removes nothing from either pool");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_that_names_one_version_is_read_over_the_pools_and_judged_for_a_locked_overwrite_before_it_removes() {
    let (pools, drives) = writable_pools(2, 4);
    let written = write_into_pool(&pools, 0, WRITABLE_OBJECT, versioned()).await;

    let deleted = delete(&pools, WRITABLE_OBJECT, ObjectOptions { versioned: true, version_id: written.version_id.clone(), delete_marker: true, m_time: written.mod_time, refuse_locked_overwrite: true, ..Default::default() }).await.expect("a version no lock protects is not kept from the delete");

    assert_eq!(deleted.version_id, written.version_id, "the answer names the version the caller addressed: {deleted:?}");
    assert!(!anywhere_holds(&drives, WRITABLE_OBJECT), "the delete removes the copy of the version it was given: the object layer does not turn the delete of a live version into a marker over it");
    let listed = versions_of(&pools, WRITABLE_OBJECT).await;
    assert!(listed.is_empty(), "the removed version is no longer answered among the versions of the name: {listed:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_expiry_of_an_unversioned_name_the_lifecycle_no_longer_confirms_is_refused_and_removes_nothing() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool(&pools, 0, WRITABLE_OBJECT, Default::default()).await;

    let err = refused(delete(&pools, WRITABLE_OBJECT, ObjectOptions { refuse_locked_overwrite: true, expiration: ExpirationOptions { expire: true, ..Default::default() }, ..Default::default() }).await);

    assert!(format!("{err}").contains("lifecycle"), "the set refuses the expiry the bucket rules do not confirm: {err:#}");
    assert!(anywhere_holds(&drives, WRITABLE_OBJECT), "a refused expiry removes nothing");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_conditional_purge_of_a_version_the_drives_answer_that_the_file_is_not_there_is_answered_that_the_name_is_not_there() {
    let (pools, _) = configured_writable_pools(1, 4, |_, _, drive| drive.named_version_read_failure = Some((WRITABLE_OBJECT.to_string(), StorageError::FileNotFound)));
    let written = write_into_pool(&pools, 0, WRITABLE_OBJECT, versioned()).await;
    let seen = Arc::new(Mutex::new(Vec::new()));

    let err = refused(delete(&pools, WRITABLE_OBJECT, ObjectOptions { check_precond_fn: Some(condition(false, seen.clone())), ..at_version(&written.version_id) }).await);

    assert!(is_err_object_not_found(&err), "{err:#}");
    assert!(seen.lock().unwrap().is_empty(), "there was no version to judge the condition on");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_marker_that_would_replace_a_version_no_pool_holds_is_not_refused_by_the_lock_check() {
    let (pools, _) = writable_pools(2, 4);

    let err = refused(delete(&pools, WRITABLE_OBJECT, ObjectOptions { versioned: true, version_id: V_ABSENT.to_string(), delete_marker: true, refuse_locked_overwrite: true, ..Default::default() }).await);

    assert!(is_err_version_not_found(&err) || is_err_object_not_found(&err), "the lock check lets a marker over an absent version through, and the delete itself answers the absence: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_movement_delete_that_would_land_in_the_pool_it_drains_is_refused_as_an_overwrite() {
    let (pools, drives) = writable_pools(2, 4);
    let written = write_into_pool(&pools, 0, WRITABLE_OBJECT, versioned()).await;

    let err = refused(delete(&pools, WRITABLE_OBJECT, ObjectOptions { data_movement: true, src_pool_idx: 0, versioned: true, version_id: written.version_id.clone(), m_time: written.mod_time, ..Default::default() }).await);

    assert!(format!("{err:?}").contains("SrcDstPoolSame") || format!("{err}").contains("pool"), "a movement that would delete the copy of the draining pool itself is refused as the overwrite it is: {err:#}");
    assert!(anywhere_holds(&drives, WRITABLE_OBJECT), "the refused movement leaves the copy of the draining pool");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_of_a_name_that_two_pools_hold_leaves_one_marker_and_answers_it() {
    let (pools, _) = writable_pools(2, 4);
    write_into_pool(&pools, 0, WRITABLE_OBJECT, versioned()).await;
    write_into_pool(&pools, 1, WRITABLE_OBJECT, versioned()).await;

    let deleted = delete(&pools, WRITABLE_OBJECT, versioned()).await.expect("a pool that can take the marker takes it");

    assert!(deleted.delete_marker, "the answer is the marker that hides the name");
    assert_eq!(deleted.name, WRITABLE_OBJECT);
    let err = pools.get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, versioned()).await.unwrap_err();
    assert!(is_err_object_not_found(&err), "the marker hides the name in every pool: {err:#}");
    let markers = versions_of(&pools, WRITABLE_OBJECT).await.into_iter().filter(|version| version.delete_marker).count();
    assert_eq!(markers, 1, "one marker was written, not one per pool");
}

const V_MOVED: &str = "22222222-2222-4222-8222-222222222222";

async fn pool_holds_moved_version(pools: &ErasureServerPools, pool: usize) -> bool {
    let options = ObjectOptions { versioned: true, version_id: V_MOVED.to_string(), ..Default::default() };
    pools.server_pools[pool].get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, options).await.is_ok()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_movement_delete_of_a_version_both_pools_hold_removes_the_copy_of_the_pool_that_is_not_its_source() {
    let mut deleted_from_the_other = 0;
    for source in 0..2usize {
        let (pools, _) = writable_pools(2, 4);
        let when = s3lite_time::Timestamp::from_secs_nanos(1_700_000_000, 0);
        let held = ObjectOptions { versioned: true, version_id: V_MOVED.to_string(), m_time: when, ..Default::default() };
        write_into_pool(&pools, 0, WRITABLE_OBJECT, held.clone()).await;
        write_into_pool(&pools, 1, WRITABLE_OBJECT, held.clone()).await;

        let answer = delete(&pools, WRITABLE_OBJECT, ObjectOptions { data_movement: true, src_pool_idx: source as _, ..held }).await;

        let other = 1 - source;
        match answer {
            Ok(info) => {
                deleted_from_the_other += 1;
                assert_eq!(info.name, WRITABLE_OBJECT, "the answer names the object as the caller named it");
                assert!(!pool_holds_moved_version(&pools, other).await, "the copy of the pool the movement does not drain is gone");
                assert!(pool_holds_moved_version(&pools, source).await, "the source pool is never touched by the delete of its own movement");
            }
            Err(err) => {
                assert!(s3lite_errkit::find::<_, DataMovementOverwriteErr>(&err).is_some(), "{err:#}");
                assert!(pool_holds_moved_version(&pools, 0).await && pool_holds_moved_version(&pools, 1).await, "a refused movement deletes nothing");
            }
        }
    }
    assert_eq!(deleted_from_the_other, 1, "the pool the destination falls to is the source of exactly one of the two runs");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_of_a_name_no_pool_holds_answers_that_the_object_is_not_there() {
    let (pools, _) = writable_pools(2, 4);

    let err = refused(delete(&pools, "nobody-wrote-this.txt", Default::default()).await);

    assert!(is_err_object_not_found(&err), "{err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_purge_of_a_version_a_pool_cannot_prove_absent_is_refused_as_a_write_quorum_loss() {
    let (pools, _) = configured_writable_pools(1, 4, |_, disk, drive| {
        if disk >= 2 {
            drive.version_read_failure = Some((WRITABLE_OBJECT.to_string(), StorageError::DiskNotFound));
        }
    });

    let err = refused(delete(&pools, WRITABLE_OBJECT, at_version(V_ABSENT)).await);

    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(&err).is_some(), "half of the drives cannot say whether they hold the version: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_conditional_purge_of_a_version_the_name_does_not_have_answers_the_missing_version_without_asking_the_condition() {
    let (pools, _) = writable_pools(1, 4);
    write_into_pool(&pools, 0, WRITABLE_OBJECT, versioned()).await;
    let seen = Arc::new(Mutex::new(Vec::new()));

    let err = refused(delete(&pools, WRITABLE_OBJECT, ObjectOptions { check_precond_fn: Some(condition(false, seen.clone())), ..at_version(V_ABSENT) }).await);

    assert!(is_err_version_not_found(&err), "{err:#}");
    assert!(seen.lock().unwrap().is_empty(), "there was no version to judge the condition on");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_marker_over_a_version_the_pools_cannot_read_is_refused_with_what_they_answered() {
    let (pools, _) = configured_writable_pools(2, 4, |pool, disk, drive| {
        if pool == 0 && disk >= 1 {
            drive.version_read_failure = Some((WRITABLE_OBJECT.to_string(), StorageError::DiskNotFound));
        }
    });

    let err = refused(delete(&pools, WRITABLE_OBJECT, ObjectOptions { versioned: true, version_id: V_ABSENT.to_string(), delete_marker: true, refuse_locked_overwrite: true, ..Default::default() }).await);

    assert!(!is_err_version_not_found(&err) && !is_err_object_not_found(&err), "the lock check does not guess a version it could not read: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_metadata_change_that_cannot_read_its_version_over_the_drives_is_refused_as_a_write_quorum_loss() {
    let (pools, drives) = writable_pools(1, 4);
    let written = write_into_pool(&pools, 0, WRITABLE_OBJECT, versioned()).await;
    for drive in drives.iter().take(3) {
        drive.go_offline();
    }

    let err = refused(delete(&pools, WRITABLE_OBJECT, ObjectOptions { metadata_chg: true, versioned: true, version_id: written.version_id.clone(), ..Default::default() }).await);

    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(&err).is_some(), "{err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_movement_delete_of_a_version_whose_pool_is_emptied_and_no_other_pool_has_room_for_is_refused_as_a_full_node() {
    let (pools, _) = configured_writable_pools(2, 4, |pool, _, drive| {
        if pool == 1 {
            drive.total_space = 0;
            drive.free_space = 0;
        }
    });
    let written = write_into_pool(&pools, 0, WRITABLE_OBJECT, versioned()).await;
    super::multipart_new_tests::decommission(&pools, 0);

    let err = refused(delete(&pools, WRITABLE_OBJECT, ObjectOptions { data_movement: true, src_pool_idx: 0, versioned: true, version_id: written.version_id.clone(), m_time: written.mod_time, ..Default::default() }).await);

    assert!(s3lite_errkit::find::<_, StorageFull>(&err).is_some(), "{err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_purge_of_a_version_whose_name_the_drives_cannot_read_is_refused_with_what_they_answered() {
    let (pools, _) = configured_writable_pools(1, 4, |_, _, drive| drive.raw_read_failure = Some((WRITABLE_OBJECT.to_string(), StorageError::DiskFull)));

    let err = refused(delete(&pools, WRITABLE_OBJECT, at_version(V_ABSENT)).await);

    assert!(s3lite_errkit::find::<_, StorageFull>(&err).is_some(), "{err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_conditional_delete_of_a_name_the_drives_cannot_read_answers_what_they_answered() {
    let (pools, _) = configured_writable_pools(1, 4, |_, _, drive| drive.raw_read_failure = Some((WRITABLE_OBJECT.to_string(), StorageError::DiskFull)));
    let seen = Arc::new(Mutex::new(Vec::new()));

    let err = refused(delete(&pools, WRITABLE_OBJECT, ObjectOptions { version_id: V_ABSENT.to_string(), check_precond_fn: Some(condition(false, seen.clone())), ..Default::default() }).await);

    assert!(!is_err_object_not_found(&err) && !is_err_version_not_found(&err), "{err:#}");
    assert!(seen.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_conditional_delete_of_a_name_whose_current_version_cannot_be_read_is_refused_without_judging_the_condition() {
    let (pools, drives) = writable_pools(1, 4);
    write(&pools, WRITABLE_OBJECT).await;
    for drive in drives.iter().take(3) {
        drive.go_offline();
    }
    let seen = Arc::new(Mutex::new(Vec::new()));

    let err = refused(delete(&pools, WRITABLE_OBJECT, ObjectOptions { check_precond_fn: Some(condition(false, seen.clone())), ..Default::default() }).await);

    assert!(s3lite_errkit::find::<_, InsufficientReadQuorum>(&err).is_some(), "{err:#}");
    assert!(seen.lock().unwrap().is_empty(), "an unverified state is not judged");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_conditional_purge_of_a_version_that_half_of_the_drives_cannot_say_they_lack_is_refused_as_a_write_quorum_loss() {
    let (pools, _) = configured_writable_pools(1, 4, |_, disk, drive| {
        if disk >= 2 {
            drive.version_read_failure = Some((WRITABLE_OBJECT.to_string(), StorageError::DiskNotFound));
        }
    });
    write_into_pool(&pools, 0, WRITABLE_OBJECT, versioned()).await;
    let seen = Arc::new(Mutex::new(Vec::new()));

    let err = refused(delete(&pools, WRITABLE_OBJECT, ObjectOptions { check_precond_fn: Some(condition(false, seen.clone())), ..at_version(V_ABSENT) }).await);

    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(&err).is_some(), "{err:#}");
    assert!(seen.lock().unwrap().is_empty(), "there was no version to judge the condition on");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_conditional_purge_of_a_version_that_half_of_the_drives_cannot_be_asked_for_is_refused_as_a_write_quorum_loss() {
    let (pools, _) = configured_writable_pools(1, 4, |_, disk, drive| {
        if disk >= 2 {
            drive.named_version_read_failure = Some((WRITABLE_OBJECT.to_string(), StorageError::DiskNotFound));
        }
    });
    write_into_pool(&pools, 0, WRITABLE_OBJECT, versioned()).await;
    let seen = Arc::new(Mutex::new(Vec::new()));

    let err = refused(delete(&pools, WRITABLE_OBJECT, ObjectOptions { check_precond_fn: Some(condition(false, seen.clone())), ..at_version(V_ABSENT) }).await);

    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(&err).is_some(), "{err:#}");
    assert!(seen.lock().unwrap().is_empty(), "there was no version to judge the condition on");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_conditional_delete_of_a_name_nobody_wrote_answers_that_the_name_is_not_there() {
    let (pools, _) = writable_pools(1, 4);
    let seen = Arc::new(Mutex::new(Vec::new()));

    let err = refused(delete(&pools, WRITABLE_OBJECT, ObjectOptions { check_precond_fn: Some(condition(false, seen.clone())), ..Default::default() }).await);

    assert!(is_err_object_not_found(&err) && !is_err_version_not_found(&err), "a delete that names no version is answered NoSuchKey: {err:#}");
    assert!(seen.lock().unwrap().is_empty(), "nothing is judged for a name the node never held");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_conditional_delete_whose_addressed_version_the_drives_refuse_to_read_ends_with_that_refusal_whether_it_purges_or_marks() {
    let (pools, _) = configured_writable_pools(1, 4, |_, _, drive| drive.named_version_read_failure = Some((WRITABLE_OBJECT.to_string(), StorageError::DiskFull)));
    let written = write_into_pool(&pools, 0, WRITABLE_OBJECT, versioned()).await;
    let seen = Arc::new(Mutex::new(Vec::new()));

    for delete_marker in [false, true] {
        let err = refused(delete(&pools, WRITABLE_OBJECT, ObjectOptions { check_precond_fn: Some(condition(false, seen.clone())), delete_marker, ..at_version(&written.version_id) }).await);

        assert!(s3lite_errkit::find::<_, StorageFull>(&err).is_some(), "delete marker {delete_marker}: {err:#}");
    }
    assert!(seen.lock().unwrap().is_empty(), "a version that cannot be read is not judged");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_marker_over_a_version_of_a_node_with_one_pool_is_not_looked_up_for_a_lock_first() {
    let (pools, drives) = writable_pools(1, 4);
    let written = write_into_pool(&pools, 0, WRITABLE_OBJECT, versioned()).await;

    let deleted = delete(&pools, WRITABLE_OBJECT, ObjectOptions { versioned: true, version_id: written.version_id.clone(), delete_marker: true, m_time: written.mod_time, refuse_locked_overwrite: true, ..Default::default() }).await.expect("a version no lock protects is not kept from the delete");

    assert_eq!(deleted.version_id, written.version_id, "{deleted:?}");
    assert!(!anywhere_holds(&drives, WRITABLE_OBJECT));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_of_a_bucket_whose_versioning_is_suspended_leaves_a_marker_over_the_name_the_pool_holds() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool(&pools, 0, WRITABLE_OBJECT, Default::default()).await;

    let marker = delete(&pools, WRITABLE_OBJECT, ObjectOptions { version_suspended: true, ..Default::default() }).await.expect("a suspended delete adds a marker");

    assert!(marker.delete_marker, "{marker:?}");
    assert!(anywhere_holds(&drives, WRITABLE_OBJECT), "the pool keeps the marker as the record of the delete");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_replicated_delete_that_names_no_version_of_an_unversioned_name_is_taken_from_every_pool_that_holds_it() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool(&pools, 0, WRITABLE_OBJECT, Default::default()).await;
    write_into_pool(&pools, 1, WRITABLE_OBJECT, Default::default()).await;

    let replicated = delete(&pools, WRITABLE_OBJECT, ObjectOptions { refuse_locked_overwrite: true, replication_request: true, ..Default::default() }).await.expect("a replicated delete of a name that keeps no versions retires its copies");

    assert_eq!(replicated.name, WRITABLE_OBJECT);
    assert!(!anywhere_holds(&drives, WRITABLE_OBJECT), "no pool keeps a copy");
}
