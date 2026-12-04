//! What the pools layer records for a POST restore of a tiered version: the marker it writes on the copy that is to be
//! rehydrated, the attempt and the lock it hands to the worker, which pool the attempt rehydrates, and how the marker of
//! a failed attempt is cleared again.
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::erasure_server_pool::tier_fixture_tests::*;
use crate::prelude::*;
use crate::*;
use crate::internal::http as xhttp;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use std::time::Duration;

const BODY: &[u8] = b"the bytes of the object the pools hold";
/// The version a write of an unversioned bucket leaves, as a restore addresses it.
const NULL_VERSION: &str = NULL_VERSION_ID;

fn at(secs: i64) -> s3lite_time::Timestamp {
    s3lite_time::Timestamp::from_secs_nanos(secs, 0)
}

/// The write of one object through the pools layer, as a client of a non-versioned bucket does it.
async fn write(pools: &ErasureServerPools) -> ObjectInfo {
    let mut body = body_of(BODY);
    pools.put_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, Default::default()).await.unwrap()
}

/// The info the pools layer answers for the writable name.
async fn info_of(pools: &ErasureServerPools) -> ObjectInfo {
    pools.get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, Default::default()).await.unwrap()
}

/// The node of `pool_count` pools whose drives are in memory, holding one tiered version of the writable name: the
/// version a POST restore addresses.
async fn tiered_node(pool_count: usize) -> Arc<ErasureServerPools> {
    let (pools, _) = writable_pools(pool_count, 4);
    install_tier_services(&pools);
    let written = write(&pools).await;
    tier_a_version(&pools, WRITABLE_BUCKET, WRITABLE_OBJECT, &written).await;
    pools
}

/// The version of the writable name that a restore of the unversioned bucket addresses.
fn version() -> VersionRef<'static> {
    VersionRef { bucket: WRITABLE_BUCKET, object: WRITABLE_OBJECT, version_id: NULL_VERSION }
}

/// The POST of a client who wants the version back for `days` and no longer than `expiry`.
fn post(days: i32, expiry: s3lite_time::Timestamp) -> ObjectOptions {
    ObjectOptions { transition: TransitionOptions { restore_request: Some(Arc::new(RestoreObjectRequest { days, ..Default::default() })), restore_expiry: expiry, ..Default::default() }, ..Default::default() }
}

/// The POST restore of the writable name as the version the client was shown.
async fn posted(pools: &ErasureServerPools, options: ObjectOptions) -> RestoreRequestStatus {
    let target = info_of(pools).await;
    match pools.restore_request(&Ctx::background(), ObjRef { bucket: WRITABLE_BUCKET, object: WRITABLE_OBJECT }, options, &target).await {
        Ok(status) => status,
        Err(error) => panic!("the POST of the restore was refused: {error:#}"),
    }
}

/// The refusal of a POST restore of the writable name.
async fn post_refused(pools: &ErasureServerPools, options: ObjectOptions) -> Error {
    let target = info_of(pools).await;
    match pools.restore_request(&Ctx::background(), ObjRef { bucket: WRITABLE_BUCKET, object: WRITABLE_OBJECT }, options, &target).await {
        Ok(status) => panic!("the POST of the restore was accepted with attempt {:?}", status.attempt.map(|attempt| attempt.id)),
        Err(error) => error,
    }
}

/// The attempt a POST started, released no matter what the test asserts next.
fn attempt_of(status: &RestoreRequestStatus) -> RestoreAttempt {
    status.attempt.clone().expect("the POST started a restore attempt")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_post_of_a_tiered_version_marks_it_ongoing_and_hands_the_restore_lock_to_its_attempt() {
    let pools = tiered_node(2).await;

    let status = posted(&pools, post(3, at(1_800_000_000))).await;
    let attempt = attempt_of(&status);
    let info = info_of(&pools).await;
    let owner = status.owner.clone().expect("the POST holds the restore lock for its attempt");

    assert_eq!(attempt.version_id, NULL_VERSION, "the attempt addresses the null version of the unversioned bucket");
    assert_eq!((attempt.e_tag.as_str(), attempt.size, attempt.mod_time), (info.e_tag.as_str(), info.size, info.mod_time), "the attempt is the version the POST resolved");
    assert!(status.obj_info.restore_ongoing, "the POST answers the version as ongoing");
    assert!(info.restore_ongoing, "the drives answer the version as ongoing");
    assert_eq!(info.user_defined.get(RESTORE_ATTEMPT_KEY).map(String::as_str), Some(attempt.id.as_str()), "the marker names this attempt alone");
    assert_eq!(info.user_defined.get(xhttp::AMZ_RESTORE_EXPIRY_DAYS).map(String::as_str), Some("3"), "the POST recorded for how many days the copy is wanted");
    assert_eq!(info.user_defined.get(xhttp::AMZ_RESTORE_REQUEST_DATE).map(String::as_str), Some(status.date.as_str()), "the request date the POST recorded is the one it answers");
    assert!(status.date.ends_with(" GMT"), "the request date is the HTTP time the tiered copy carries: {date}", date = status.date);
    assert!(!owner.ctx.is_cancelled(), "the worker of the attempt may keep working under the handed-over lock");
    owner.release();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_post_of_a_version_that_never_left_for_a_tier_is_refused() {
    let (pools, _) = writable_pools(2, 4);
    install_tier_services(&pools);
    write(&pools).await;

    let failure = post_refused(&pools, post(3, at(1_800_000_000))).await;

    assert!(s3lite_errkit::find::<_, InvalidObjectState>(&failure).is_some(), "a version whose content is local cannot be restored: {failure:#}");
    assert!(!info_of(&pools).await.restore_ongoing, "the refused POST left no marker on the drives");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_post_of_a_name_no_pool_holds_answers_that_the_version_is_gone() {
    let (pools, _) = writable_pools(2, 4);
    install_tier_services(&pools);

    let gone = ObjectInfo { version_id: NULL_VERSION.to_string(), ..Default::default() };
    let failure = match pools.as_ref().restore_request(&Ctx::background(), ObjRef { bucket: WRITABLE_BUCKET, object: WRITABLE_OBJECT }, post(1, at(1_800_000_000)), &gone).await {
        Ok(status) => panic!("the POST of a name no pool holds was accepted: {:?}", status.attempt.map(|attempt| attempt.id)),
        Err(error) => error,
    };

    assert!(is_err_version_not_found(&failure), "the pools answer the absence of the version: {failure:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_post_while_the_restore_of_the_version_is_running_answers_that_a_restore_is_in_progress() {
    let pools = tiered_node(2).await;
    let first = posted(&pools, post(3, at(1_800_000_000))).await;
    let held = first.owner.clone().expect("the running restore holds the lock of the version");

    let failure = post_refused(&pools, post(3, at(1_800_000_000))).await;
    held.release();

    assert!(s3lite_errkit::has(&failure, &RestoreError::RestoreInProgress), "the drives show the ongoing marker of the running restore: {failure:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_post_that_cannot_take_the_restore_lock_of_a_version_no_restore_holds_gives_up_retryably() {
    let pools = tiered_node(2).await;
    let held = pools.take_restore_owner(&Ctx::background(), version(), None).await.expect("the restore lock of the version is free");

    let failure = post_refused(&pools, post(3, at(1_800_000_000))).await;
    held.release();

    assert!(s3lite_errkit::find::<_, OperationTimedOut>(&failure).is_some(), "no restore holds the version, so the POST is asked to retry: {failure:#}");
    assert!(!info_of(&pools).await.restore_ongoing, "the POST that never took the lock wrote no marker");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_pools_answer_that_no_restore_of_a_version_is_running_until_a_post_marks_it() {
    let pools = tiered_node(2).await;

    assert!(!pools.restore_running(&Ctx::background(), version()).await.unwrap(), "a tiered version without a marker restores nothing");
    let status = posted(&pools, post(2, at(1_800_000_000))).await;
    let owner = status.owner.clone().expect("the POST holds the restore lock for its attempt");

    assert!(pools.restore_running(&Ctx::background(), version()).await.unwrap(), "the marker of the attempt makes the restore a running one");
    owner.release();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_pool_an_attempt_rehydrates_is_the_one_that_holds_the_version_it_marked() {
    let pools = tiered_node(2).await;
    let status = posted(&pools, post(3, at(1_800_000_000))).await;
    let attempt = attempt_of(&status);
    let owner = status.owner.clone().expect("the POST holds the restore lock for its attempt");

    let options = ObjectOptions { transition: TransitionOptions { attempt: Some(Arc::new(attempt.clone())), ..Default::default() }, ..Default::default() };
    let (index, error) = pools.restore_pool_idx(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, &options).await;

    assert!(error.is_none(), "the pool that holds the version answers the marker of the attempt: {error:?}");
    assert!(matches!(index, 0 | 1), "the version is placed in one of the two pools of the node");
    let held = match pools.server_pools[index as usize].get_hashed_set(WRITABLE_OBJECT).read_restore_generation(&Ctx::background(), version()).await {
        Ok(generation) => generation,
        Err(error) => panic!("the pool answers for the version: {error:#}"),
    };
    assert!(attempt.owns_generation(&held, WRITABLE_BUCKET, WRITABLE_OBJECT), "the pool the restore was sent to is the one carrying its marker");
    owner.release();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_attempt_for_a_name_no_pool_holds_finds_nothing_to_restore() {
    let pools = tiered_node(2).await;

    let attempt = RestoreAttempt { id: "an-attempt-of-an-absent-name".into(), version_id: NULL_VERSION.into(), ..Default::default() };
    let options = ObjectOptions { transition: TransitionOptions { attempt: Some(Arc::new(attempt)), ..Default::default() }, ..Default::default() };
    let (index, error) = pools.restore_pool_idx(&Ctx::background(), WRITABLE_BUCKET, "a-name-nothing-wrote", &options).await;

    assert_eq!(index, -1);
    assert!(is_err_version_not_found(&error.expect("no pool holds the name the attempt addresses")), "the pools answer the absence of the version the attempt addresses");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_attempt_whose_marker_no_pool_answers_is_superseded() {
    let pools = tiered_node(2).await;
    let status = posted(&pools, post(3, at(1_800_000_000))).await;
    let attempt = attempt_of(&status);
    let owner = status.owner.clone().expect("the POST holds the restore lock for its attempt");

    let other = RestoreAttempt { id: "another-attempt".into(), ..attempt.clone() };
    let options = ObjectOptions { transition: TransitionOptions { attempt: Some(Arc::new(other)), ..Default::default() }, ..Default::default() };
    let (index, error) = pools.restore_pool_idx(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, &options).await;

    assert_eq!(index, -1);
    assert!(s3lite_errkit::has(&error.expect("a pool holds the version but not this marker"), &RestoreError::RestoreSuperseded));
    owner.release();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_pool_a_direct_caller_restores_is_the_one_that_holds_the_name() {
    let pools = tiered_node(2).await;

    let (index, error) = pools.restore_pool_idx(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, &Default::default()).await;

    assert!(error.is_none(), "the pools answer the pool of the name: {error:?}");
    assert!(matches!(index, 0 | 1));

    let (index, error) = pools.restore_pool_idx(&Ctx::background(), WRITABLE_BUCKET, "a-name-nothing-wrote", &Default::default()).await;

    assert_eq!(index, -1);
    assert!(is_err_object_not_found(&error.expect("the name is not in any pool")), "the pools answer the absence of the name");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_reset_of_a_failed_attempt_clears_the_marker_it_left() {
    let pools = tiered_node(2).await;
    let status = posted(&pools, post(3, at(1_800_000_000))).await;
    let attempt = attempt_of(&status);
    let owner = status.owner.clone().expect("the POST holds the restore lock for its attempt");
    owner.release();

    let options = ObjectOptions { transition: TransitionOptions { attempt: Some(Arc::new(attempt.clone())), ..Default::default() }, ..Default::default() };
    pools.reset_restore_status(WRITABLE_BUCKET, WRITABLE_OBJECT, &options).await.unwrap();

    let info = info_of(&pools).await;
    assert!(!info.restore_ongoing, "the marker of the failed attempt is gone");
    assert_eq!(info.user_defined.get(RESTORE_ATTEMPT_KEY), None, "the reset removed the marker and the request fields with it");
    assert_eq!(info.user_defined.get(xhttp::AMZ_RESTORE), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_reset_of_another_attempt_leaves_the_marker_of_the_running_one_alone() {
    let pools = tiered_node(2).await;
    let status = posted(&pools, post(3, at(1_800_000_000))).await;
    let attempt = attempt_of(&status);
    let owner = status.owner.clone().expect("the POST holds the restore lock for its attempt");
    owner.release();

    let other = RestoreAttempt { id: "another-attempt".into(), ..attempt };
    let options = ObjectOptions { transition: TransitionOptions { attempt: Some(Arc::new(other)), ..Default::default() }, ..Default::default() };
    pools.reset_restore_status(WRITABLE_BUCKET, WRITABLE_OBJECT, &options).await.unwrap();

    let info = info_of(&pools).await;
    assert!(info.restore_ongoing, "a reset of an attempt that is not the one on the version clears nothing");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_reset_of_a_restore_that_names_no_attempt_clears_no_marker_and_answers_done() {
    let pools = tiered_node(2).await;
    let status = posted(&pools, post(3, at(1_800_000_000))).await;
    let owner = status.owner.clone().expect("the POST holds the restore lock for its attempt");
    owner.release();

    // The restore surface of the pools takes the options its caller hands it, and a caller may name only the version
    // without an attempt of its own (erasure_server_pool/object_layer_surface_tests.rs:403 hands exactly such options
    // to restore_transitioned_object). The reset then addresses that version and finds a marker it does not own.
    let options = ObjectOptions { version_id: NULL_VERSION.to_string(), ..Default::default() };
    pools.reset_restore_status(WRITABLE_BUCKET, WRITABLE_OBJECT, &options).await.expect("a reset without an attempt is answered, not refused");

    let info = info_of(&pools).await;
    assert!(info.restore_ongoing, "a reset that names no attempt leaves the marker of the attempt that posted the restore where it is");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_recovery_of_a_failed_restore_clears_the_marker_in_the_background() {
    let pools = tiered_node(2).await;
    *pools.deps.ilm.restore_recovery_delays.write() = vec![Duration::from_millis(5), Duration::from_millis(5)];
    let status = posted(&pools, post(3, at(1_800_000_000))).await;
    let attempt = attempt_of(&status);
    let owner = status.owner.clone().expect("the POST holds the restore lock for its attempt");
    owner.release();

    let options = ObjectOptions { transition: TransitionOptions { attempt: Some(Arc::new(attempt)), ..Default::default() }, ..Default::default() };
    pools.recover_restore_status(WRITABLE_BUCKET, WRITABLE_OBJECT, options);

    for _ in 0..40 {
        if !info_of(&pools).await.restore_ongoing {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the background recovery did not clear the marker of the failed attempt");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_recovery_of_a_failed_restore_stops_when_the_node_stops() {
    let pools = tiered_node(2).await;
    *pools.deps.ilm.restore_recovery_delays.write() = vec![Duration::from_secs(60)];
    let status = posted(&pools, post(3, at(1_800_000_000))).await;
    let attempt = attempt_of(&status);
    let owner = status.owner.clone().expect("the POST holds the restore lock for its attempt");
    owner.release();

    pools.deps.ilm.restore_shutdown.cancel();
    let options = ObjectOptions { transition: TransitionOptions { attempt: Some(Arc::new(attempt)), ..Default::default() }, ..Default::default() };
    pools.recover_restore_status(WRITABLE_BUCKET, WRITABLE_OBJECT, options);

    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(info_of(&pools).await.restore_ongoing, "a node that is stopping does not clear the marker of a restore it will not run");
}

/// The node of `tiered_node` together with its drives, so that a test can make them go bad after the version is tiered.
async fn tiered_node_and_drives(pool_count: usize) -> (Arc<ErasureServerPools>, Vec<Arc<crate::erasure_server_pool::pool_drive_tests::TestDrive>>) {
    let (pools, drives) = writable_pools(pool_count, 4);
    install_tier_services(&pools);
    let written = write(&pools).await;
    tier_a_version(&pools, WRITABLE_BUCKET, WRITABLE_OBJECT, &written).await;
    (pools, drives)
}

/// The pool that holds the tiered version.
async fn holding_pool(pools: &ErasureServerPools) -> usize {
    let copies = pools.copies_of_version(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), NULL_VERSION).await.unwrap();
    copies.expect("a pool holds the tiered version")[0].index
}

/// A pool that is being decommissioned serves no restore.
fn decommission(pools: &ErasureServerPools, pool: usize) {
    let mut meta = pools.pool_meta.read().clone();
    meta.dont_save = true;
    while meta.pools.len() < 2 {
        meta.pools.push(PoolStatus::default());
    }
    meta.pools[pool].decommission = Some(PoolDecommissionInfo { start_size: 400, ..Default::default() });
    *pools.pool_meta.write() = meta;
}

/// The next `reads` reads of the record of the writable name that each drive is asked for are refused.
fn refuse_reads(drives: &[Arc<crate::erasure_server_pool::pool_drive_tests::TestDrive>], reads: usize) {
    for drive in drives {
        for _ in 0..reads {
            drive.raw_read_refusals.lock().push_back((WRITABLE_OBJECT.to_string(), StorageError::DiskFull));
        }
    }
}

fn marker_of(attempt: &RestoreAttempt) -> ObjectOptions {
    ObjectOptions { transition: TransitionOptions { attempt: Some(Arc::new(attempt.clone())), ..Default::default() }, ..Default::default() }
}

fn object_ref() -> ObjRef<'static> {
    ObjRef { bucket: WRITABLE_BUCKET, object: WRITABLE_OBJECT }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_post_of_a_version_only_a_pool_being_decommissioned_holds_answers_that_the_version_is_gone() {
    let pools = tiered_node(2).await;
    decommission(&pools, holding_pool(&pools).await);

    let failure = post_refused(&pools, post(3, at(1_800_000_000))).await;

    assert!(is_err_version_not_found(&failure), "a pool that is being emptied is not restored into: {failure:#}");
    assert!(!info_of(&pools).await.restore_ongoing, "no marker was written");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_post_whose_marker_the_drives_refuse_fails_and_leaves_the_version_without_a_marker() {
    let (pools, drives) = tiered_node_and_drives(2).await;
    *pools.deps.ilm.restore_recovery_delays.write() = vec![Duration::from_millis(5)];
    let target = info_of(&pools).await;
    for drive in &drives {
        drive.refuse_metadata_writes(StorageError::DiskFull);
    }

    let result = ErasureServerPools::restore_request(&pools, &Ctx::background(), object_ref(), post(3, at(1_800_000_000)), &target).await;

    let failure = result.err().expect("the drives refused the marker of the restore");
    assert!(!s3lite_errkit::has(&failure, &RestoreError::RestoreInProgress), "{failure:#}");
    assert!(drives.iter().any(|drive| *drive.refused_metadata_writes.lock() > 0), "the POST did try to write its marker");
    assert!(!info_of(&pools).await.restore_ongoing, "the version holds no marker of the refused POST");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_post_that_cannot_tell_whether_a_restore_runs_answers_with_what_stopped_it_not_with_a_timeout() {
    let (pools, drives) = tiered_node_and_drives(2).await;
    let held = pools.take_restore_owner(&Ctx::background(), version(), None).await.expect("the restore lock of the version is free");
    let target = info_of(&pools).await;
    refuse_reads(&drives, 1);

    let result = ErasureServerPools::restore_request(&pools, &Ctx::background(), object_ref(), post(3, at(1_800_000_000)), &target).await;
    held.release();

    let failure = result.err().expect("the lock is held and the drives cannot say who holds it");
    assert!(s3lite_errkit::has(&failure, &ErasureError::ReadQuorum), "the pools could not read the version: {failure:#}");
    assert!(!s3lite_errkit::has(&failure, &RestoreError::RestoreInProgress), "{failure:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restore_that_cannot_be_read_from_the_drives_is_neither_running_nor_idle() {
    let (pools, drives) = tiered_node_and_drives(2).await;
    refuse_reads(&drives, 1);

    let failure = pools.restore_running(&Ctx::background(), version()).await.expect_err("the pools cannot tell");

    assert!(s3lite_errkit::has(&failure, &ErasureError::ReadQuorum), "{failure:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_attempt_whose_version_the_drives_cannot_read_is_reset_instead_of_restored() {
    let (pools, drives) = tiered_node_and_drives(2).await;
    let status = posted(&pools, post(3, at(1_800_000_000))).await;
    let attempt = attempt_of(&status);
    status.owner.clone().expect("the POST holds the restore lock for its attempt").release();
    refuse_reads(&drives, 1);

    let (index, error) = pools.restore_pool_idx(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, &marker_of(&attempt)).await;

    assert_eq!(index, -1);
    let error = error.expect("the pools cannot read the version the attempt marked");
    assert!(s3lite_errkit::find::<_, RestoreResetError>(&error).is_some(), "the caller is told to reset the attempt: {error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_direct_restore_whose_version_the_drives_cannot_read_is_reset_instead_of_restored() {
    let (pools, drives) = tiered_node_and_drives(2).await;
    refuse_reads(&drives, 3);

    let (index, error) = pools.restore_pool_idx(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, &Default::default()).await;

    assert_eq!(index, -1);
    let error = error.expect("the pools cannot read the version");
    assert!(s3lite_errkit::find::<_, RestoreResetError>(&error).is_some(), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_attempt_whose_version_only_a_pool_being_decommissioned_holds_is_superseded() {
    let pools = tiered_node(2).await;
    let status = posted(&pools, post(3, at(1_800_000_000))).await;
    let attempt = attempt_of(&status);
    status.owner.clone().expect("the POST holds the restore lock for its attempt").release();
    decommission(&pools, holding_pool(&pools).await);

    let (index, error) = pools.restore_pool_idx(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, &marker_of(&attempt)).await;

    assert_eq!(index, -1);
    assert!(s3lite_errkit::has(&error.expect("the only pool that holds the version is being emptied"), &RestoreError::RestoreSuperseded));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_post_of_a_version_that_is_already_restored_renews_the_restore_without_a_new_attempt() {
    let pools = tiered_node(2).await;
    let pool = holding_pool(&pools).await;
    let (_, error) = pools.server_pools[pool]
        .get_hashed_set(WRITABLE_OBJECT)
        .update_restore_status(&Ctx::background(), version(), &mut |_: &ObjectInfo, metadata: &mut HashMap<String, String>, _: &HashMap<String, bool>| -> Result<()> {
            metadata.insert(xhttp::AMZ_RESTORE.to_string(), completed_restore_obj(at(1_800_000_000)).string());
            Ok(())
        })
        .await;
    assert!(error.is_none(), "the restored copy is recorded: {error:?}");

    let status = posted(&pools, post(5, at(1_900_000_000))).await;

    assert!(status.attempt.is_none() && status.owner.is_none(), "a copy that still holds its restored data needs no new attempt");
    assert!(!status.obj_info.restore_ongoing, "the renewal is not an ongoing restore");
    assert_eq!(info_of(&pools).await.restore_expires, at(1_900_000_000), "the restored copy lives until the new expiry");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_post_and_a_reset_that_wait_for_the_object_lock_longer_than_they_may_give_up() {
    let pools = tiered_node(2).await;
    let target = info_of(&pools).await;
    let held = pools.restore_lock(WRITABLE_BUCKET, WRITABLE_OBJECT);
    let holder = held.get_lock(&Ctx::background(), &pools.deps.operation_timeout).await.expect("nobody holds the object lock yet");
    pools.deps.operation_timeout.timeout.store(Duration::from_millis(100).as_nanos() as i64, std::sync::atomic::Ordering::SeqCst);

    let failure = ErasureServerPools::restore_request(&pools, &Ctx::background(), object_ref(), post(3, at(1_800_000_000)), &target).await.err().expect("the POST waited for a lock another writer holds");
    let reset = pools.reset_restore_status_with_context(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, &Default::default()).await;
    held.unlock_exclusive(holder);

    assert!(s3lite_errkit::find::<_, OperationTimedOut>(&failure).is_some(), "the POST timed out on the lock: {failure:#}");
    let reset = reset.expect_err("the reset waited for the same lock");
    assert!(s3lite_errkit::find::<_, OperationTimedOut>(&reset).is_some(), "{reset:#}");
    assert!(!info_of(&pools).await.restore_ongoing, "the POST that gave up wrote no marker");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reset_the_drives_refuse_keeps_the_marker_and_the_recovery_gives_up_after_its_last_try() {
    let (pools, drives) = tiered_node_and_drives(2).await;
    let status = posted(&pools, post(3, at(1_800_000_000))).await;
    let attempt = attempt_of(&status);
    status.owner.clone().expect("the POST holds the restore lock for its attempt").release();
    for drive in &drives {
        drive.refuse_metadata_writes(StorageError::DiskFull);
    }
    let refused = || drives.iter().map(|drive| *drive.refused_metadata_writes.lock()).sum::<usize>();

    let failure = pools.reset_restore_status(WRITABLE_BUCKET, WRITABLE_OBJECT, &marker_of(&attempt)).await.expect_err("the drives refuse to clear the marker");
    let per_try = refused();
    *pools.deps.ilm.restore_recovery_delays.write() = vec![Duration::from_millis(5), Duration::from_millis(5)];
    pools.recover_restore_status(WRITABLE_BUCKET, WRITABLE_OBJECT, marker_of(&attempt));
    for _ in 0..200 {
        if refused() >= 3 * per_try {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }

    assert!(per_try > 0, "{failure:#}");
    assert_eq!(refused(), 3 * per_try, "the recovery tried once for each delay it was given, and no more");
    assert!(info_of(&pools).await.restore_ongoing, "no try cleared the marker");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restore_the_drives_each_mark_with_another_attempt_is_running() {
    let (pools, drives) = tiered_node_and_drives(1).await;
    for (position, drive) in drives.iter().enumerate() {
        drive.alter_versions(WRITABLE_BUCKET, WRITABLE_OBJECT, |version| {
            version.metadata.insert(xhttp::AMZ_RESTORE.to_string(), ongoing_restore_obj().string());
            version.metadata.insert(RESTORE_ATTEMPT_KEY.to_string(), format!("attempt-{position}"));
        });
    }

    let running = pools.restore_running(&Ctx::background(), version()).await.expect("the drives agree on the version, not on its restore");

    assert!(running, "the markers of the attempts are the ones that are ongoing");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_post_whose_caller_is_gone_before_the_restore_lock_is_taken_answers_the_cancellation_and_not_a_retry() {
    let pools = tiered_node(1).await;
    let target = info_of(&pools).await;
    let ctx = Ctx::background().child();
    ctx.cancel();

    let failure = ErasureServerPools::restore_request(&pools, &ctx, object_ref(), post(3, at(1_800_000_000)), &target).await.err().expect("the caller is gone");

    assert!(s3lite_ctx::is_canceled(&failure) && s3lite_errkit::find::<_, OperationTimedOut>(&failure).is_none(), "{failure:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_post_of_a_version_whose_earlier_attempt_left_its_marker_takes_the_version_over_with_an_attempt_of_its_own() {
    let pools = tiered_node(1).await;
    let first = posted(&pools, post(3, at(1_800_000_000))).await;
    let earlier = attempt_of(&first);
    first.owner.clone().expect("the attempt holds the lock of the version").release();
    assert!(info_of(&pools).await.restore_ongoing, "the earlier attempt left its marker on the version");

    let second = posted(&pools, post(3, at(1_800_000_000))).await;
    let later = attempt_of(&second);
    second.owner.clone().expect("the attempt holds the lock of the version").release();

    assert_ne!(later.id, earlier.id, "the POST made an attempt of its own");
    assert_eq!(info_of(&pools).await.user_defined.get(RESTORE_ATTEMPT_KEY).map(String::as_str), Some(later.id.as_str()), "the marker names the new attempt alone");
}
