//! The delete one pool cannot answer alone: a version that every pool holding a copy of it must
//! give up, the condition and the retention gate judged once on the logical version, and the order
//! that keeps the authoritative copy until every other pool has cleaned up.
use crate::erasure_server_pool::pool_drive_tests::TestDrive;
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::*;
use crate::prelude::*;
use futures::future::BoxFuture;
use crate::internal::bucket::object::lock as objectlock;
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

const FIRST: &[u8] = b"the bytes of the first write";
const SECOND: &[u8] = b"the bytes of the second write, which is longer";

/// The options of a caller of a versioned bucket: the flag the S3 layer sets from the bucket metadata.
fn versioned() -> ObjectOptions {
    ObjectOptions { versioned: true, ..Default::default() }
}

/// What each judged callback was handed: the version it judged and how reading it as data ended.
type Judged = Arc<Mutex<Vec<String>>>;

fn judged() -> Judged {
    Arc::new(Mutex::new(Vec::new()))
}

fn answers_of(seen: &Judged) -> Vec<String> {
    seen.lock().unwrap().clone()
}

fn judge(seen: &Judged, info: &ObjectInfo, failure: Option<&Error>, role: &str) {
    let read = failure.map_or_else(
        || "read".to_string(),
        |err| {
            if is_err_object_not_found(&err) || is_err_version_not_found(&err) {
                "absent".to_string()
            } else {
                "refused".to_string()
            }
        },
    );
    seen.lock().unwrap().push(format!("{role}:{}:{read}", info.version_id));
}

/// The If-Match condition of a delete: it answers `answers` and records the version it judged.
fn condition(answers: bool, seen: Judged) -> CheckPreconditionFn {
    Arc::new(move |info: ObjectInfo| -> BoxFuture<'static, bool> {
        judge(&seen, &info, None, "condition");
        Box::pin(async move { answers })
    })
}

/// The metadata callback of a delete: it records the logical version and can refuse the delete.
fn metadata_callback(seen: Judged, refuse: bool) -> EvalMetadataFn {
    eval_metadata_fn_sync(move |info: &mut ObjectInfo, failure: Option<Error>| {
        judge(&seen, info, failure.as_ref(), "metadata");
        if refuse {
            return (ReplicateDecision::default(), Some(anyhow::anyhow!("the bucket refused this delete")));
        }
        (ReplicateDecision::default(), None)
    })
}

/// The retention gate of a delete: it records the logical version and can refuse the delete.
fn retention_gate(seen: Judged, refuse: bool) -> EvalRetentionBypassFn {
    Arc::new(move |info: ObjectInfo, failure: Option<Error>| -> BoxFuture<'static, Result<()>> {
        judge(&seen, &info, failure.as_ref(), "gate");
        Box::pin(async move {
            if refuse {
                Err(anyhow::anyhow!("the retention of the version refuses this delete"))
            } else {
                Ok(())
            }
        })
    })
}

async fn write(pools: &ErasureServerPools, bytes: &'static [u8], options: ObjectOptions) -> ObjectInfo {
    let ctx = Ctx::background();
    let mut body = body_of(bytes);
    pools.put_object(&ctx, ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, options).await.unwrap()
}

/// The same write into one named pool, as the pools layer itself writes when a pool receives a copy.
async fn write_into_pool(pools: &ErasureServerPools, pool: usize, bytes: &'static [u8]) -> ObjectInfo {
    let mut body = body_of(bytes);
    pools.server_pools[pool].put_object(ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, Default::default()).await.unwrap()
}

async fn delete(pools: &ErasureServerPools, options: ObjectOptions) -> Result<ObjectInfo> {
    pools.delete_object(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, options).await
}

async fn info_of(pools: &ErasureServerPools, options: ObjectOptions) -> ObjectInfo {
    pools.get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, options).await.unwrap()
}

async fn read_failure(pools: &ErasureServerPools, options: ObjectOptions) -> Error {
    pools.get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, options).await.unwrap_err()
}

/// The drives of one pool of a `writable_pools(2, 4)` node.
fn drives_of(drives: &[Arc<TestDrive>], pool: usize) -> &[Arc<TestDrive>] {
    &drives[pool * 4..pool * 4 + 4]
}

fn holds(drives: &[Arc<TestDrive>], pool: usize) -> bool {
    drives_of(drives, pool).iter().any(|drive| drive.holds_object(WRITABLE_BUCKET, WRITABLE_OBJECT))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_purge_of_one_version_checks_every_pool_that_holds_no_copy_of_it() {
    let (pools, drives) = writable_pools(2, 4);
    let written = write(&pools, FIRST, versioned()).await;
    assert!(holds(&drives, 0) || holds(&drives, 1), "one pool holds the version");

    let named = ObjectOptions { versioned: true, version_id: written.version_id.clone(), ..Default::default() };
    let removed = delete(&pools, named.clone()).await.unwrap();

    assert_eq!(removed.name, WRITABLE_OBJECT, "the answer names the object as the caller named it");
    assert!(removed.replication_decision.is_empty(), "nothing was replicated for a plain purge");
    assert!(is_err_version_not_found(&read_failure(&pools, named).await), "the version the request named is gone");
    assert!(is_err_object_not_found(&read_failure(&pools, versioned()).await), "the name now stands for nothing");
    assert!(!holds(&drives, 0) && !holds(&drives, 1), "the pool that held it gave it up, and the other never wrote one");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_condition_the_object_fails_refuses_the_delete_before_any_pool_is_touched() {
    let (pools, drives) = writable_pools(2, 4);
    write(&pools, FIRST, Default::default()).await;
    let seen = judged();

    let err = delete(&pools, ObjectOptions { check_precond_fn: Some(condition(true, seen.clone())), ..Default::default() }).await.unwrap_err();

    assert!(s3lite_errkit::find::<_, PreConditionFailed>(&err).is_some(), "the condition decided: {err:#}");
    assert_eq!(answers_of(&seen).len(), 1, "the condition was judged once, not once per pool");
    assert_eq!(info_of(&pools, Default::default()).await.size, FIRST.len() as i64, "the object is untouched");
    assert!(holds(&drives, 0) || holds(&drives, 1), "no pool removed a version");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_condition_the_object_passes_is_never_judged_again_by_the_pool_that_deletes() {
    let (pools, drives) = writable_pools(2, 4);
    let written = write(&pools, FIRST, versioned()).await;
    let seen = judged();

    delete(&pools, ObjectOptions { versioned: true, check_precond_fn: Some(condition(false, seen.clone())), ..Default::default() }).await.unwrap();

    assert_eq!(answers_of(&seen), vec![format!("condition:{}:read", written.version_id)], "the pools layer judged it once on the logical version");
    assert!(is_err_object_not_found(&read_failure(&pools, versioned()).await), "the versioned bucket hid the name with a marker");
    let kept = info_of(&pools, ObjectOptions { versioned: true, version_id: written.version_id.clone(), ..Default::default() }).await;
    assert_eq!(kept.version_id, written.version_id, "the marker hides the version, it does not remove it");
    assert!(holds(&drives, 0) || holds(&drives, 1), "the hidden version is still on a drive");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_metadata_callback_judges_the_version_the_name_stands_for() {
    let (pools, _) = writable_pools(2, 4);
    let written = write(&pools, FIRST, versioned()).await;
    let seen = judged();

    delete(&pools, ObjectOptions {
        versioned: true,
        check_precond_fn: Some(condition(false, judged())),
        eval_metadata_fn: Some(metadata_callback(seen.clone(), false)),
        ..Default::default()
    })
    .await
    .unwrap();

    assert_eq!(answers_of(&seen), vec![format!("metadata:{}:read", written.version_id)], "the callback judged the newest version of the name");
    assert!(is_err_object_not_found(&read_failure(&pools, versioned()).await), "the delete still left its marker");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_metadata_callback_that_refuses_the_delete_keeps_every_copy() {
    let (pools, drives) = writable_pools(2, 4);
    let written = write(&pools, FIRST, versioned()).await;
    let seen = judged();

    let err = delete(&pools, ObjectOptions {
        versioned: true,
        check_precond_fn: Some(condition(false, judged())),
        eval_metadata_fn: Some(metadata_callback(seen.clone(), true)),
        ..Default::default()
    })
    .await
    .unwrap_err();

    assert!(err.to_string().contains("the bucket refused this delete"), "the callback answer is the answer: {err:#}");
    assert_eq!(answers_of(&seen).len(), 1, "a refused delete never reached a pool");
    let kept = info_of(&pools, ObjectOptions { versioned: true, version_id: written.version_id.clone(), ..Default::default() }).await;
    assert_eq!(kept.version_id, written.version_id, "the version is still there");
    assert!(holds(&drives, 0) || holds(&drives, 1), "no drive was touched");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_callback_judging_a_delete_marker_is_handed_the_failure_of_reading_it_as_data() {
    let (pools, _) = writable_pools(2, 4);
    let written = write(&pools, FIRST, versioned()).await;
    let hidden = delete(&pools, versioned()).await.unwrap();
    assert!(hidden.delete_marker, "the first delete left a marker");
    assert!(!hidden.version_id.is_empty(), "the marker is a version of its own");
    let seen = judged();

    let named = ObjectOptions {
        versioned: true,
        version_id: hidden.version_id.clone(),
        check_precond_fn: Some(condition(false, judged())),
        eval_metadata_fn: Some(metadata_callback(seen.clone(), false)),
        ..Default::default()
    };
    delete(&pools, named).await.unwrap();

    assert_eq!(answers_of(&seen), vec![format!("metadata:{}:refused", hidden.version_id)], "a marker is not data, and the callback was told so");
    let back = info_of(&pools, versioned()).await;
    assert_eq!(back.version_id, written.version_id, "removing the marker reveals the version it hid");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_callback_of_a_name_hidden_by_a_marker_is_handed_an_absent_name() {
    let (pools, _) = writable_pools(2, 4);
    write(&pools, FIRST, versioned()).await;
    let hidden = delete(&pools, versioned()).await.unwrap();
    let seen = judged();

    delete(&pools, ObjectOptions {
        versioned: true,
        check_precond_fn: Some(condition(false, judged())),
        eval_metadata_fn: Some(metadata_callback(seen.clone(), false)),
        ..Default::default()
    })
    .await
    .unwrap();

    assert_eq!(answers_of(&seen), vec![format!("metadata:{}:absent", hidden.version_id)], "the current version is the marker: the name reads as absent");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_null_version_of_a_key_is_the_version_the_callbacks_judge() {
    let (pools, _) = writable_pools(2, 4);
    write(&pools, FIRST, Default::default()).await;
    let seen = judged();

    delete(&pools, ObjectOptions {
        check_precond_fn: Some(condition(false, judged())),
        eval_metadata_fn: Some(metadata_callback(seen.clone(), false)),
        ..Default::default()
    })
    .await
    .unwrap();

    assert_eq!(answers_of(&seen), vec!["metadata::read"], "a key of a bucket that is not versioned has one version with no id");
    assert!(is_err_object_not_found(&read_failure(&pools, Default::default()).await), "the null version was removed with the name");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_key_whose_version_is_a_real_version_has_no_null_version_for_the_callbacks() {
    let (pools, _) = writable_pools(2, 4);
    let written = write(&pools, FIRST, versioned()).await;
    let seen = judged();

    // Versioning was turned off after this write: the caller says the key is not versioned now.
    delete(&pools, ObjectOptions {
        version_suspended: true,
        check_precond_fn: Some(condition(false, judged())),
        eval_metadata_fn: Some(metadata_callback(seen.clone(), false)),
        ..Default::default()
    })
    .await
    .unwrap();

    assert_eq!(answers_of(&seen), vec![format!("metadata:{}:absent", written.version_id)], "the copy the lookup found is judged, and the version with no id it asked for is absent");
    assert!(is_err_object_not_found(&read_failure(&pools, versioned()).await), "the name now answers nothing");
    let kept = info_of(&pools, ObjectOptions { versioned: true, version_id: written.version_id.clone(), ..Default::default() }).await;
    assert_eq!(kept.version_id, written.version_id, "the version written while the bucket was versioned is still history");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_retention_gate_judges_the_logical_version_before_the_metadata_callback() {
    let (pools, _) = writable_pools(2, 4);
    write(&pools, FIRST, Default::default()).await;
    let seen = judged();

    delete(&pools, ObjectOptions {
        check_precond_fn: Some(condition(false, judged())),
        eval_retention_bypass_fn: Some(retention_gate(seen.clone(), false)),
        eval_metadata_fn: Some(metadata_callback(seen.clone(), false)),
        ..Default::default()
    })
    .await
    .unwrap();

    assert_eq!(
        answers_of(&seen),
        vec!["gate::read", "metadata::read"],
        "the gate decides first, and both are handed the same logical version"
    );
    assert!(is_err_object_not_found(&read_failure(&pools, Default::default()).await), "the delete went through");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_retention_gate_that_refuses_the_delete_keeps_the_version() {
    let (pools, drives) = writable_pools(2, 4);
    write(&pools, FIRST, Default::default()).await;
    let seen = judged();

    let err = delete(&pools, ObjectOptions {
        check_precond_fn: Some(condition(false, judged())),
        eval_retention_bypass_fn: Some(retention_gate(seen.clone(), true)),
        eval_metadata_fn: Some(metadata_callback(seen.clone(), false)),
        ..Default::default()
    })
    .await
    .unwrap_err();

    assert!(err.to_string().contains("the retention of the version refuses this delete"), "the gate answer is the answer: {err:#}");
    assert_eq!(answers_of(&seen).len(), 1, "a refused gate never reached the metadata callback");
    assert_eq!(info_of(&pools, Default::default()).await.size, FIRST.len() as i64, "the version is still readable");
    assert!(holds(&drives, 0) || holds(&drives, 1), "no drive was touched");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_marker_replacement_gate_decides_on_the_logical_version_of_an_unversioned_key() {
    let (pools, _) = writable_pools(2, 4);
    write(&pools, FIRST, Default::default()).await;
    let seen = judged();

    // The S3 layer of a bucket whose marker would replace a stored version asks for this gate.
    delete(&pools, ObjectOptions {
        refuse_locked_overwrite: true,
        eval_metadata_fn: Some(metadata_callback(seen.clone(), false)),
        ..Default::default()
    })
    .await
    .unwrap();

    assert_eq!(answers_of(&seen), vec!["metadata::read"], "the gate judged the same version the callback judged, and let it pass");
    assert!(is_err_object_not_found(&read_failure(&pools, Default::default()).await), "the unlocked version was removed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_copy_in_the_other_pool_is_retired_before_the_authoritative_copy() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool(&pools, 0, FIRST).await;
    write_into_pool(&pools, 1, SECOND).await;
    assert!(holds(&drives, 0) && holds(&drives, 1), "both pools hold a copy of the name");

    delete(&pools, ObjectOptions { check_precond_fn: Some(condition(false, judged())), ..Default::default() }).await.unwrap();

    assert!(!holds(&drives, 0), "the copy that does not win reads went first");
    assert!(!holds(&drives, 1), "and the authoritative copy with it");
    assert!(is_err_object_not_found(&read_failure(&pools, Default::default()).await), "the name is gone");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_that_refuses_to_be_retired_keeps_the_authoritative_version() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool(&pools, 0, FIRST).await;
    write_into_pool(&pools, 1, SECOND).await;
    for drive in &drives {
        drive.delete_failures.lock().push_back(StorageError::DiskNotFound);
    }

    let err = delete(&pools, ObjectOptions { check_precond_fn: Some(condition(false, judged())), ..Default::default() }).await.unwrap_err();

    assert!(!is_err_object_not_found(&err) && !is_err_version_not_found(&err), "a drive that would not delete is reported, not hidden: {err:#}");
    assert_eq!(info_of(&pools, Default::default()).await.size, SECOND.len() as i64, "the authoritative copy is still the name");
    assert!(holds(&drives, 0) && holds(&drives, 1), "no copy was removed after the cleanup failed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_condition_of_a_delete_is_judged_once_even_when_the_name_is_in_both_pools() {
    let (pools, _) = writable_pools(2, 4);
    write_into_pool(&pools, 0, FIRST).await;
    write_into_pool(&pools, 1, SECOND).await;
    let seen = judged();
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = {
        let calls = calls.clone();
        let seen = seen.clone();
        Arc::new(move |info: ObjectInfo| -> BoxFuture<'static, bool> {
            calls.fetch_add(1, Ordering::SeqCst);
            judge(&seen, &info, None, "condition");
            Box::pin(async move { false })
        })
    };

    delete(&pools, ObjectOptions { check_precond_fn: Some(counted), ..Default::default() }).await.unwrap();

    assert_eq!(calls.load(Ordering::SeqCst), 1, "the condition judges the logical version, not every copy");
    assert_eq!(answers_of(&seen).len(), 1, "and it is handed one version");
}

/// A write into one named pool with the options of the request that made it, so a test can put a
/// version of the name into a chosen pool and say the instant it was written.
async fn write_into_pool_with(pools: &ErasureServerPools, pool: usize, bytes: &'static [u8], options: ObjectOptions) -> ObjectInfo {
    let mut body = body_of(bytes);
    pools.server_pools[pool].put_object(ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, options).await.unwrap()
}

/// The answer of one named pool alone, so a test can check a copy without reading the whole node.
async fn info_in_pool(pools: &ErasureServerPools, pool: usize, options: ObjectOptions) -> ObjectInfo {
    pools.server_pools[pool].get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, options).await.unwrap()
}

/// The instant a test writes a copy at: the copy with the newest time is the one that wins reads.
fn at(secs: i64) -> s3lite_time::Timestamp {
    s3lite_time::Timestamp::from_unix(secs, 0).expect("an instant in range")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_purge_is_refused_when_a_pool_without_a_copy_cannot_prove_the_version_is_absent() {
    // The other pool holds no copy of the version, and half of its drives cannot read the metadata of
    // the name at all. Reading that pool still answers "not here" with a read quorum, but
    // acknowledging a purge needs more drives than that: the drives that do not answer may hold a
    // copy the purge would leave behind.
    let (pools, drives) = configured_writable_pools(2, 4, |pool, disk, drive| {
        if pool == 1 && disk >= 2 {
            drive.version_read_failure = Some((WRITABLE_OBJECT.to_string(), StorageError::DiskNotFound));
        }
    });
    let written = write_into_pool_with(&pools, 0, FIRST, versioned()).await;

    let named = ObjectOptions { versioned: true, version_id: written.version_id.clone(), ..Default::default() };
    let err = delete(&pools, named).await.unwrap_err();

    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(&err).is_some(), "a pool that cannot prove the absence cannot acknowledge the purge: {err:#}");
    assert_eq!(info_in_pool(&pools, 0, ObjectOptions { versioned: true, version_id: written.version_id.clone(), ..Default::default() }).await.version_id, written.version_id, "the refused purge left the version where it was");
    assert!(holds(&drives, 0), "the pool that holds the copy still holds it");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_of_an_unversioned_key_is_refused_when_a_pool_goes_dark_before_its_null_version_is_read() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool(&pools, 0, FIRST).await;
    let seen = judged();
    // The pool that holds no copy stops answering while the condition of the delete is judged. The
    // name was read from the healthy pool a moment before, so this is not absence: the null version
    // the callbacks judge simply cannot be read, and a delete is never acknowledged on a half-read node.
    let dark = drives.clone();
    let judged_in_condition = seen.clone();
    let condition = Arc::new(move |info: ObjectInfo| -> BoxFuture<'static, bool> {
        judge(&judged_in_condition, &info, None, "condition");
        for drive in drives_of(&dark, 1) {
            drive.go_offline();
        }
        Box::pin(async move { false })
    });

    let err = delete(&pools, ObjectOptions {
        check_precond_fn: Some(condition),
        eval_metadata_fn: Some(metadata_callback(seen.clone(), false)),
        ..Default::default()
    })
    .await
    .unwrap_err();

    assert!(!is_err_object_not_found(&err) && !is_err_version_not_found(&err), "an unreadable pool is not an absent one: {err:#}");
    assert_eq!(answers_of(&seen), vec!["condition::read".to_string()], "the delete stopped before the metadata callback judged anything");
    assert_eq!(info_in_pool(&pools, 0, Default::default()).await.size, FIRST.len() as i64, "the null version of the key is still readable where it is held");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_null_marker_another_pool_holds_is_the_version_the_callbacks_judge_of_a_suspended_bucket() {
    let (pools, _) = writable_pools(2, 4);
    // The key was written while the bucket was versioned, and the bucket was then suspended: the
    // delete of that period left a null delete marker in the pool that held the copy.
    write_into_pool_with(&pools, 1, FIRST, ObjectOptions { versioned: true, m_time: at(1_700_000_000), ..Default::default() }).await;
    pools.server_pools[1].delete_object(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, ObjectOptions { version_suspended: true, m_time: at(1_700_000_100), ..Default::default() }).await.unwrap();
    // A later write of the same name landed in the other pool, and it is the copy that wins reads.
    let newest = write_into_pool_with(&pools, 0, SECOND, ObjectOptions { versioned: true, m_time: at(1_700_000_200), ..Default::default() }).await;
    let seen = judged();

    delete(&pools, ObjectOptions {
        version_suspended: true,
        check_precond_fn: Some(condition(false, seen.clone())),
        eval_metadata_fn: Some(metadata_callback(seen.clone(), false)),
        ..Default::default()
    })
    .await
    .unwrap();

    assert_eq!(
        answers_of(&seen),
        vec![format!("condition:{}:read", newest.version_id), format!("metadata:{NULL_VERSION_ID}:absent")],
        "the condition judges the copy that wins reads, and the version with no id it asks for is the marker of the other pool"
    );
    assert!(is_err_object_not_found(&read_failure(&pools, versioned()).await), "the delete hid the name again");
    let kept = info_in_pool(&pools, 0, ObjectOptions { versioned: true, version_id: newest.version_id.clone(), ..Default::default() }).await;
    assert_eq!(kept.version_id, newest.version_id, "the version the marker hides is kept as history");
}

/// The metadata callback of a delete the bucket replicates: it decides that one target must take it.
fn replicating_metadata_callback(seen: Judged, arn: &'static str) -> EvalMetadataFn {
    eval_metadata_fn_sync(move |info: &mut ObjectInfo, failure: Option<Error>| {
        judge(&seen, info, failure.as_ref(), "metadata");
        let mut decision = ReplicateDecision::default();
        decision.set(ReplicateTargetDecision { replicate: true, arn: arn.to_string(), id: "replica-rule".to_string(), ..Default::default() });
        (decision, None)
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_callbacks_of_a_purge_judge_the_addressed_version_itself() {
    let (pools, _) = writable_pools(2, 4);
    let written = write(&pools, FIRST, versioned()).await;
    let seen = judged();

    delete(&pools, ObjectOptions {
        versioned: true,
        version_id: written.version_id.clone(),
        eval_metadata_fn: Some(metadata_callback(seen.clone(), false)),
        ..Default::default()
    })
    .await
    .unwrap();

    assert_eq!(answers_of(&seen), vec![format!("metadata:{}:read", written.version_id)], "the version the caller named is the version the callbacks judge, merged from the pools that answered it");
    let err = read_failure(&pools, ObjectOptions { versioned: true, version_id: written.version_id.clone(), ..Default::default() }).await;
    assert!(is_err_object_not_found(&err) || is_err_version_not_found(&err), "the purged version is gone: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_whose_pool_answers_that_the_object_is_gone_is_still_retired() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool_with(&pools, 0, FIRST, ObjectOptions { m_time: at(1_700_000_000), ..Default::default() }).await;
    write_into_pool_with(&pools, 1, SECOND, ObjectOptions { m_time: at(1_700_000_100), ..Default::default() }).await;
    for drive in drives_of(&drives, 0) {
        drive.delete_failures.lock().push_back(StorageError::FileNotFound);
    }

    delete(&pools, ObjectOptions { check_precond_fn: Some(condition(false, judged())), ..Default::default() }).await.unwrap();

    assert!(!holds(&drives, 1), "the authoritative copy was removed after the other pool answered");
    assert!(pools.server_pools[1].get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, Default::default()).await.is_err(), "a pool that answers that the name is gone already has agreed: the delete is acknowledged and the authoritative copy went with it");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_whose_pool_answers_that_the_version_is_gone_is_still_retired() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool_with(&pools, 0, FIRST, ObjectOptions { m_time: at(1_700_000_000), ..Default::default() }).await;
    write_into_pool_with(&pools, 1, SECOND, ObjectOptions { m_time: at(1_700_000_100), ..Default::default() }).await;
    for drive in drives_of(&drives, 0) {
        drive.delete_failures.lock().push_back(StorageError::FileVersionNotFound);
    }

    delete(&pools, ObjectOptions { check_precond_fn: Some(condition(false, judged())), ..Default::default() }).await.unwrap();

    assert!(!holds(&drives, 1), "the authoritative copy was removed after the other pool answered");
    assert!(pools.server_pools[1].get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, Default::default()).await.is_err(), "a pool that no longer holds that version has agreed too: the delete is acknowledged and the authoritative copy went with it");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_retention_gate_of_an_unversioned_key_alone_decides_the_delete() {
    let (pools, _) = writable_pools(2, 4);
    write(&pools, FIRST, Default::default()).await;
    let seen = judged();

    delete(&pools, ObjectOptions {
        refuse_locked_overwrite: true,
        eval_retention_bypass_fn: Some(retention_gate(seen.clone(), false)),
        ..Default::default()
    })
    .await
    .unwrap();

    assert_eq!(answers_of(&seen), vec!["gate::read".to_string()], "the gate judged the null version of the key, and no metadata callback was there to judge it again");
    assert!(is_err_object_not_found(&read_failure(&pools, Default::default()).await), "the gate allowed the delete, so the key is gone and its marker replacement needs no second refusal");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_replication_decision_of_the_metadata_callback_travels_with_the_delete() {
    let (pools, _) = writable_pools(2, 4);
    write(&pools, FIRST, Default::default()).await;
    let seen = judged();

    let removed = delete(&pools, ObjectOptions {
        check_precond_fn: Some(condition(false, judged())),
        eval_metadata_fn: Some(replicating_metadata_callback(seen.clone(), "arn:aws:s3:::replica")),
        ..Default::default()
    })
    .await
    .unwrap();

    assert_eq!(answers_of(&seen), vec!["metadata::read".to_string()], "the callback judged the null version of the key once, and the condition that came before it judged the same name");
    assert_eq!(removed.replication_decision, "arn:aws:s3:::replica=true;false;arn:aws:s3:::replica;replica-rule", "the decision the callback made for the delete is the decision the delete reports to the caller");
}

/// The options a replicated DELETE of a delete marker brings: the source says with
/// `x-s3lite-source-deletemarker` that the version it names is a marker, and the
/// If-Match header of the same request keeps the delete on the reconciled path.
fn replicated_marker_delete(version_id: String) -> ObjectOptions {
    ObjectOptions {
        versioned: true,
        version_id,
        delete_marker: true,
        replication_request: true,
        ..Default::default()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_marker_a_replicated_delete_names_with_its_header_is_judged_as_an_absent_version() {
    let (pools, _) = writable_pools(2, 4);
    let written = write(&pools, FIRST, versioned()).await;
    let marker = delete(&pools, versioned()).await.unwrap();
    let seen = judged();

    let removed = delete(&pools, ObjectOptions {
        check_precond_fn: Some(condition(false, judged())),
        eval_metadata_fn: Some(metadata_callback(seen.clone(), false)),
        ..replicated_marker_delete(marker.version_id.clone())
    })
    .await
    .unwrap();

    assert_eq!(
        answers_of(&seen),
        vec![format!("metadata:{}:absent", marker.version_id)],
        "the caller said the version it names is a marker, so the callback is handed the failure of reading a marker as data, not the refusal a metadata update of it would get"
    );
    assert_eq!((removed.version_id, removed.delete_marker), (marker.version_id.clone(), true), "the marker the header names is the version the delete answers");
    assert!(is_err_object_not_found(&read_failure(&pools, versioned()).await), "the name stays hidden: the target applies the marker the source replicated, it does not uncover the version under it");
    let kept = info_of(&pools, ObjectOptions { versioned: true, version_id: written.version_id.clone(), ..Default::default() }).await;
    assert_eq!(kept.version_id, written.version_id, "the version the marker hides is still history");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_replicated_marker_of_a_suspended_key_is_judged_on_the_versions_of_the_name() {
    // The same header on a request with no versionId: the marker this site has to
    // write is not a version it holds, so the callbacks judge the versions of the
    // name instead of the null version an unversioned key would stand for.
    let (pools, _) = writable_pools(2, 4);
    let written = write(&pools, FIRST, versioned()).await;
    let seen = judged();

    let answered = delete(&pools, ObjectOptions {
        versioned: false,
        version_suspended: true,
        version_id: String::new(),
        delete_marker: true,
        replication_request: true,
        refuse_locked_overwrite: true,
        check_precond_fn: Some(condition(false, judged())),
        eval_retention_bypass_fn: Some(retention_gate(seen.clone(), false)),
        eval_metadata_fn: Some(metadata_callback(seen.clone(), false)),
        ..Default::default()
    })
    .await
    .unwrap();

    assert_eq!(
        answers_of(&seen),
        vec![format!("gate:{}:read", written.version_id), format!("metadata:{}:read", written.version_id)],
        "a marker delete is not the unqualified delete of a null version: the gate judged the versions of the name and left the locked-overwrite refusal standing, and the callback judged the same versions"
    );
    assert!(answered.delete_marker, "the suspended bucket answers with the marker the request describes");
    assert!(is_err_object_not_found(&read_failure(&pools, versioned()).await), "the name now reads as absent");
    let kept = info_of(&pools, ObjectOptions { versioned: true, version_id: written.version_id.clone(), ..Default::default() }).await;
    assert_eq!(kept.version_id, written.version_id, "the version written while the bucket was versioned is still history");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_marker_replacement_gate_refuses_the_delete_of_an_unversioned_key_whose_version_is_under_legal_hold() {
    let (pools, drives) = writable_pools(2, 4);
    let held = HashMap::from([(objectlock::AMZ_OBJECT_LOCK_LEGAL_HOLD.to_string(), "ON".to_string())]);
    write_into_pool(&pools, 1, FIRST).await;
    write_into_pool_with(&pools, 0, SECOND, ObjectOptions { user_defined: held, ..Default::default() }).await;
    let seen = judged();

    let err = delete(&pools, ObjectOptions { refuse_locked_overwrite: true, eval_metadata_fn: Some(metadata_callback(seen.clone(), false)), ..Default::default() }).await.err().expect("the version is under a legal hold");

    assert!(s3lite_errkit::find::<_, ObjectLocked>(&err).is_some(), "{err:#}");
    assert!(holds(&drives, 0) || holds(&drives, 1), "nothing was deleted");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_marker_replacement_gate_of_a_versioned_key_has_no_null_version_to_refuse() {
    let (pools, _) = writable_pools(2, 4);
    write(&pools, FIRST, versioned()).await;
    let seen = judged();

    let marker = delete(&pools, ObjectOptions { refuse_locked_overwrite: true, check_precond_fn: Some(condition(false, seen.clone())), eval_metadata_fn: Some(metadata_callback(seen.clone(), false)), ..versioned() }).await.expect("a versioned delete is not a replacement of the null version");

    assert!(marker.delete_marker, "{marker:?}");
    assert_eq!(answers_of(&seen).len(), 2, "the condition and the callback judged the logical version once each");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_versions_of_a_name_the_drives_cannot_be_asked_for_end_the_delete_of_its_latest_version_with_that_failure() {
    let (pools, drives) = configured_writable_pools(2, 4, |_, _, drive| drive.named_version_read_failure = Some((WRITABLE_OBJECT.to_string(), StorageError::DiskFull)));
    write(&pools, FIRST, versioned()).await;
    let seen = judged();

    let err = delete(&pools, ObjectOptions { check_precond_fn: Some(condition(false, seen.clone())), eval_metadata_fn: Some(metadata_callback(seen.clone(), false)), ..versioned() }).await.err().expect("the drives refuse the read of the version");

    assert!(s3lite_errkit::find::<_, StorageFull>(&err).is_some(), "{err:#}");
    assert!(holds(&drives, 0) || holds(&drives, 1), "nothing was deleted");
}
