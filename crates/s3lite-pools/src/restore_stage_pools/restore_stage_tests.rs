//! The staged restore of a tiered version over the pools of a node whose drives are all in memory: the restore lock
//! a caller takes for itself, the pool that must still hold the version, the copy the tier gives back to the drives,
//! and the marker a restore that published nothing leaves and clears again.
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::erasure_server_pool::tier_fixture_tests::*;
use crate::internal::http as xhttp;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::object::ReadRequest;
use s3lite_types::reloc::ilm::is_restored_object_on_disk;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncReadExt;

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

/// The bytes a read through the pools answers for the writable name.
async fn read_back(pools: &ErasureServerPools) -> Vec<u8> {
    let request = ReadRequest { rs: None, headers: http::HeaderMap::new() };
    let mut reader = pools.get_object_n_info(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), request, ObjectOptions::default()).await.unwrap();
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).await.unwrap();
    reader.close().unwrap();
    bytes
}

/// The node of `pool_count` pools whose drives are in memory, holding one tiered version of the writable name,
/// with the tier that holds the copy the transition moved there.
async fn tiered_node(pool_count: usize) -> (Arc<ErasureServerPools>, Arc<MemoryTier>) {
    let (pools, _) = writable_pools(pool_count, 4);
    let tier = install_tier_services(&pools);
    let written = write(&pools).await;
    tier_a_version(&pools, WRITABLE_BUCKET, WRITABLE_OBJECT, &written).await;
    (pools, tier)
}

/// The version of the writable name that a restore of the unversioned bucket addresses.
fn version() -> VersionRef<'static> {
    VersionRef { bucket: WRITABLE_BUCKET, object: WRITABLE_OBJECT, version_id: NULL_VERSION }
}

/// The name of the writable object as the pools layer keeps it.
fn object() -> ObjRef<'static> {
    ObjRef { bucket: WRITABLE_BUCKET, object: WRITABLE_OBJECT }
}

/// The POST of a client who wants the version back for `days` and no longer than `expiry`.
fn post(days: i32, expiry: s3lite_time::Timestamp) -> ObjectOptions {
    ObjectOptions { transition: TransitionOptions { restore_request: Some(Arc::new(RestoreObjectRequest { days, ..Default::default() })), restore_expiry: expiry, ..Default::default() }, ..Default::default() }
}

/// The POST restore of the writable name as the version the client was shown.
async fn posted(pools: &ErasureServerPools, options: ObjectOptions) -> RestoreRequestStatus {
    let target = info_of(pools).await;
    match pools.restore_request(&Ctx::background(), object(), options, &target).await {
        Ok(status) => status,
        Err(error) => panic!("the POST of the restore was refused: {error:#}"),
    }
}

/// Releases the restore lock a POST handed over, so a later test can tell what a caller without it does.
fn release(status: &RestoreRequestStatus) {
    if let Some(owner) = &status.owner {
        owner.release();
    }
}

/// The options of the worker that finishes the POST: the attempt it must finish, the version by its own id, the
/// request the POST recorded, and the restore lock the POST hands over while it still holds it.
fn worker_options(status: &RestoreRequestStatus, hand_over_lock: bool) -> ObjectOptions {
    ObjectOptions {
        version_id: NULL_VERSION.into(),
        transition: TransitionOptions {
            restore_request: Some(Arc::new(RestoreObjectRequest { days: 3, ..Default::default() })),
            attempt: status.attempt.clone().map(Arc::new),
            owner: hand_over_lock.then(|| status.owner.clone()).flatten(),
            restore_date: status.date.clone(),
            ..Default::default()
        },
        ..Default::default()
    }
}

/// The options of a caller that restores the version itself: no attempt, so no marker of POST.
fn own_options(days: i32, version_id: &str) -> ObjectOptions {
    ObjectOptions { version_id: version_id.into(), transition: TransitionOptions { restore_request: Some(Arc::new(RestoreObjectRequest { days, ..Default::default() })), ..Default::default() }, ..Default::default() }
}

/// The options that name the pool a running restore works on: the attempt of the POST and nothing else.
fn attempt_options(status: &RestoreRequestStatus) -> ObjectOptions {
    ObjectOptions { transition: TransitionOptions { attempt: status.attempt.clone().map(Arc::new), ..Default::default() }, ..Default::default() }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_restore_of_a_tiered_version_puts_its_bytes_back_on_the_drives() {
    let (pools, tier) = tiered_node(2).await;
    let status = posted(&pools, post(3, at(1_800_000_000))).await;

    pools.restore_transitioned_object(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, worker_options(&status, true)).await.expect("the restore of the tiered version");

    let info = info_of(&pools).await;
    assert_eq!(
        (info.transitioned_object.status.as_str(), info.transitioned_object.tier.as_str(), info.transitioned_object.version_id.as_str()),
        ("complete", TIER_NAME, REMOTE_VERSION),
        "the version keeps the tier it came from: the copy the restore published is the temporary one"
    );
    assert!(!info.restore_ongoing, "the restore that published its copy cleared the ongoing marker");
    assert_eq!(info.user_defined.get(xhttp::AMZ_RESTORE_EXPIRY_DAYS).map(String::as_str), Some("3"), "the restored copy keeps the days the client asked for");
    assert_eq!(info.user_defined.get(xhttp::AMZ_RESTORE_REQUEST_DATE).map(String::as_str), Some(status.date.as_str()), "the restored copy keeps the date of the POST that asked for it");
    let header = info.user_defined.get(xhttp::AMZ_RESTORE).cloned().unwrap_or_default();
    assert!(header.starts_with("ongoing-request=\"false\""), "the version answers a completed restore: {header}");
    assert!(is_restored_object_on_disk(&info.user_defined), "the completed restore tells the read path that a copy is on the drives");
    assert_eq!(read_back(&pools).await, BODY, "the bytes the tier held read back through the pools");

    tier.refuse_reads();
    assert_eq!(read_back(&pools).await, BODY, "the restored version is served by the drives, not by the tier");
    let uploads = tier.uploads();
    let [uploaded] = uploads.as_slice() else { panic!("the restore uploaded to the tier again") };
    assert_eq!(tier.bytes_of(&uploaded.key), BODY, "the tier keeps its copy, so the restored one can expire and the tier serves again");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_restore_takes_the_lock_of_the_version_itself_when_the_post_no_longer_holds_it() {
    let (pools, _) = tiered_node(2).await;
    let status = posted(&pools, post(3, at(1_800_000_000))).await;
    release(&status);

    pools.restore_transitioned_object(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, worker_options(&status, true)).await.expect("a restore whose handed-over lock ended takes the lock again");

    assert_eq!(read_back(&pools).await, BODY, "the version is restored under the lock the restore took itself");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_restore_of_a_version_that_is_not_tiered_is_refused_before_anything_is_staged() {
    let (pools, _) = writable_pools(2, 4);
    install_tier_services(&pools);
    write(&pools).await;

    let failure = pools.restore_transitioned_object(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, own_options(3, NULL_VERSION)).await.unwrap_err();

    assert!(s3lite_errkit::find::<_, InvalidObjectState>(&failure).is_some(), "a version whose content is local has nothing to stage: {failure:#}");
    assert_eq!(read_back(&pools).await, BODY, "the refused restore left the local copy readable");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_restore_of_a_name_no_pool_holds_answers_that_the_named_version_is_gone() {
    let (pools, _) = tiered_node(2).await;

    let failure = pools.restore_transitioned_object(&Ctx::background(), WRITABLE_BUCKET, "a-name-nothing-wrote", own_options(3, NULL_VERSION)).await.unwrap_err();

    assert!(is_err_version_not_found(&failure), "the restore names a version of a name no pool holds: {failure:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_restore_of_a_name_no_pool_holds_without_a_version_answers_the_absence_of_the_name() {
    let (pools, _) = tiered_node(2).await;

    let failure = pools.restore_transitioned_object(&Ctx::background(), WRITABLE_BUCKET, "a-name-nothing-wrote", own_options(3, "")).await.unwrap_err();

    assert!(is_err_object_not_found(&failure), "the pools answer the absence of the name the restore addresses: {failure:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_pool_a_restore_was_sent_to_must_still_hold_the_version_it_marked() {
    let (pools, _) = tiered_node(2).await;
    let status = posted(&pools, post(3, at(1_800_000_000))).await;
    let options = attempt_options(&status);
    let (index, error) = pools.restore_pool_idx(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, &options).await;
    assert!(error.is_none(), "the pool that holds the marker answers: {error:?}");

    pools.check_placed(&Ctx::background(), object(), &options, index).await.expect("the pool the restore was sent to still holds the version");
    let failure = pools.check_placed(&Ctx::background(), object(), &options, index + 1).await.unwrap_err();

    assert!(s3lite_errkit::has(&failure, &RestoreError::RestoreMoved), "a restore whose version lives in another pool stops: {failure:#}");
    release(&status);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_placed_hook_of_a_restore_answers_for_the_pool_it_was_given() {
    let (pools, _) = tiered_node(2).await;
    let status = posted(&pools, post(3, at(1_800_000_000))).await;
    let options = attempt_options(&status);
    let (index, _) = pools.restore_pool_idx(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, &options).await;

    let placed = pools.pool_placed_fn(object(), &options, index);
    placed(Ctx::background()).await.expect("the version is in the pool the restore was sent to");
    let moved = pools.pool_placed_fn(object(), &options, index + 1);
    let failure = moved(Ctx::background()).await.unwrap_err();

    assert!(s3lite_errkit::has(&failure, &RestoreError::RestoreMoved), "the hook reports a version that moved away: {failure:#}");
    release(&status);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_object_lock_of_a_restore_is_the_lock_of_the_writes_of_that_name() {
    let (pools, _) = tiered_node(2).await;

    let lock = pools.pool_lock_fn(object());
    let (context, release_lock) = lock(Ctx::background()).await.expect("the restore takes the object lock of the name");
    assert!(!context.context().is_cancelled(), "the lock of the restore lives while its commit runs");
    release_lock();

    let again = pools.pool_lock_fn(object());
    let (context, release_again) = again(Ctx::background()).await.expect("the lock is free again after the release");
    assert!(!context.context().is_cancelled(), "the lock taken again lives while its holder keeps it");
    release_again();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_clear_hook_of_a_failed_restore_removes_the_marker_of_its_attempt() {
    let (pools, _) = tiered_node(2).await;
    let status = posted(&pools, post(3, at(1_800_000_000))).await;
    let options = attempt_options(&status);
    release(&status);
    assert!(info_of(&pools).await.restore_ongoing, "the marker of the attempt is on the version before the hook runs");

    (pools.pools_clear_marker(object(), &options))();

    for _ in 0..40 {
        if !info_of(&pools).await.restore_ongoing {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the clear hook of the restore did not remove the marker of its attempt");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_owner_of_the_latest_version_is_taken_by_the_id_that_version_has() {
    let (pools, _) = tiered_node(2).await;
    let (index, error) = pools.restore_pool_idx(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, &Default::default()).await;
    assert!(error.is_none(), "the pools answer the pool of the name: {error:?}");
    let set = pools.server_pools[index as usize].get_hashed_set(WRITABLE_OBJECT);
    let mut options = ObjectOptions::default();

    let owner = pools.take_owner_of_latest(&Ctx::background(), object(), &mut options, &set).await.expect("the restore lock of the version is free");

    assert_eq!(options.version_id, NULL_VERSION, "a restore of no version names the version that is latest now");
    owner.release();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_caller_without_a_timeout_takes_the_restore_lock_when_its_holder_releases_it() {
    let (pools, _) = tiered_node(2).await;
    *pools.deps.ilm.restore_lock_timeout.write() = new_dynamic_timeout(Duration::from_millis(5), Duration::from_millis(5));
    let held = pools.take_restore_owner(&Ctx::background(), version(), None).await.expect("the restore lock of the version is free");
    let waiting = {
        let pools = pools.clone();
        tokio::spawn(async move { pools.take_restore_owner(&Ctx::background(), version(), None).await })
    };

    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(!waiting.is_finished(), "a caller that names no timeout keeps asking for the restore lock");
    held.release();

    waiting.await.expect("the waiting caller is still running").expect("it takes the lock when the holder releases it").release();
}

/// The node whose drives are handed back too, so a test can damage what they hold.
async fn tiered_node_and_drives(pool_count: usize) -> (Arc<ErasureServerPools>, Vec<Arc<crate::erasure_server_pool::pool_drive_tests::TestDrive>>) {
    let (pools, drives) = writable_pools(pool_count, 4);
    install_tier_services(&pools);
    let written = write(&pools).await;
    tier_a_version(&pools, WRITABLE_BUCKET, WRITABLE_OBJECT, &written).await;
    (pools, drives)
}

/// The record of the writable name is no valid record on any drive, so no pool can say what it holds.
fn damage_every_record(drives: &[Arc<crate::erasure_server_pool::pool_drive_tests::TestDrive>]) {
    for drive in drives {
        drive.hold_xl_meta(WRITABLE_BUCKET, WRITABLE_OBJECT, b"this is no xl.meta".to_vec());
    }
}

async fn wait_until_the_marker_is_gone(pools: &ErasureServerPools) {
    for _ in 0..40 {
        if !info_of(pools).await.restore_ongoing {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the marker of the attempt was not cleared");
}

#[tokio::test(start_paused = true)]
async fn a_restore_that_waits_for_the_capability_check_longer_than_the_check_may_take_is_refused_and_clears_its_marker() {
    let (pools, _) = tiered_node(2).await;
    let status = posted(&pools, post(3, at(1_800_000_000))).await;
    let turn = pools.deps.ilm.restore_capability.turn.acquire().await.expect("nobody checks the capability yet");

    let failure = pools.restore_transitioned_object(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, worker_options(&status, true)).await.expect_err("the check of the capability never got its turn");
    drop(turn);

    assert!(format!("{failure:#}").contains("native restore is unavailable"), "{failure:#}");
    wait_until_the_marker_is_gone(&pools).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_marker_the_drives_refuse_to_clear_is_retried_by_the_hook_once_for_each_recovery_delay() {
    let (pools, drives) = tiered_node_and_drives(2).await;
    let status = posted(&pools, post(3, at(1_800_000_000))).await;
    let options = attempt_options(&status);
    release(&status);
    for drive in &drives {
        drive.refuse_metadata_writes(StorageError::DiskFull);
    }
    let refused = || drives.iter().map(|drive| *drive.refused_metadata_writes.lock()).sum::<usize>();
    let failure = pools.reset_restore_status_with_context(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, &options).await.expect_err("the drives refuse to clear the marker");
    let per_try = refused();
    *pools.deps.ilm.restore_recovery_delays.write() = vec![Duration::from_millis(5), Duration::from_millis(5)];

    (pools.pools_clear_marker(object(), &options))();
    for _ in 0..200 {
        if refused() >= 4 * per_try {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }

    assert!(per_try > 0, "{failure:#}");
    assert_eq!(refused(), 4 * per_try, "the hook reset once and the recovery tried once for each delay it was given");
    assert!(info_of(&pools).await.restore_ongoing, "no try cleared the marker");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restore_of_a_version_whose_records_no_drive_can_read_ends_with_that_damage() {
    let (pools, drives) = tiered_node_and_drives(2).await;
    let status = posted(&pools, post(3, at(1_800_000_000))).await;
    let options = attempt_options(&status);
    release(&status);
    damage_every_record(&drives);

    let by_attempt = pools.restore_transitioned_object(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, worker_options(&status, false)).await.expect_err("the pool of the attempt cannot be read");
    let by_lookup = pools.restore_transitioned_object(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, own_options(3, NULL_VERSION)).await.expect_err("the pools cannot say where the version is");
    let placed_by_attempt = pools.check_placed(&Ctx::background(), object(), &options, 0).await.expect_err("the pool of the attempt cannot be read");
    let placed_by_lookup = pools.check_placed(&Ctx::background(), object(), &own_options(3, NULL_VERSION), 0).await.expect_err("the pools cannot say where the version is");

    for (label, failure) in [("by attempt", by_attempt), ("placed by attempt", placed_by_attempt)] {
        assert!(s3lite_errkit::find::<_, InsufficientReadQuorum>(&failure).is_some(), "{label}: the drives of the attempt's pool cannot answer: {failure:#}");
    }
    for (label, failure) in [("by lookup", by_lookup), ("placed by lookup", placed_by_lookup)] {
        assert!(s3lite_errkit::has(&failure, &StorageError::FileCorrupt), "{label}: the lookup reads the damage itself: {failure:#}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_owner_of_the_latest_version_cannot_be_taken_when_no_drive_can_say_which_version_that_is() {
    let (pools, drives) = tiered_node_and_drives(2).await;
    let (index, _) = pools.restore_pool_idx(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, &Default::default()).await;
    let set = pools.server_pools[index as usize].get_hashed_set(WRITABLE_OBJECT);
    damage_every_record(&drives);
    let mut options = ObjectOptions::default();

    let failure = pools.take_owner_of_latest(&Ctx::background(), object(), &mut options, &set).await.err().expect("the latest version cannot be read");

    assert!(options.version_id.is_empty(), "no version was named");
    assert!(s3lite_errkit::has(&failure, &StorageError::FileCorrupt), "{failure:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_caller_whose_deadline_passes_while_it_waits_for_the_restore_lock_stops_waiting() {
    let (pools, _) = tiered_node(2).await;
    let held = pools.take_restore_owner(&Ctx::background(), version(), None).await.expect("the restore lock of the version is free");
    let ctx = Ctx::background().with_timeout(Duration::from_millis(300));

    let failure = pools.restore_transitioned_object(&ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, own_options(3, NULL_VERSION)).await.expect_err("the lock never comes free");
    held.release();

    assert!(s3lite_errkit::find::<_, OperationTimedOut>(&failure).is_some(), "{failure:#}");
    assert_eq!(read_back(&pools).await, BODY, "the version was not touched");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_pool_check_of_a_restore_of_a_name_no_pool_holds_answers_the_absence_unchanged() {
    let (pools, _) = tiered_node(2).await;
    let absent = ObjRef { bucket: WRITABLE_BUCKET, object: "a-name-nothing-wrote" };

    let failure = pools.check_placed(&Ctx::background(), absent, &own_options(3, ""), 0).await.expect_err("no pool holds the name");

    assert!(is_err_object_not_found(&failure) && s3lite_errkit::find::<_, RestoreResetError>(&failure).is_none(), "{failure:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restore_whose_version_only_pools_being_emptied_hold_is_superseded() {
    let (pools, _) = tiered_node(2).await;
    let status = posted(&pools, post(3, at(1_800_000_000))).await;
    release(&status);
    let mut meta = pools.pool_meta.read().clone();
    meta.dont_save = true;
    while meta.pools.len() < 2 {
        meta.pools.push(PoolStatus::default());
    }
    for pool in &mut meta.pools {
        pool.decommission = Some(PoolDecommissionInfo { start_size: 400, ..Default::default() });
    }
    *pools.pool_meta.write() = meta;

    let failure = pools.restore_transitioned_object(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, worker_options(&status, false)).await.expect_err("the pools that hold the version are being emptied");

    assert!(s3lite_errkit::has(&failure, &RestoreError::RestoreSuperseded), "{failure:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_caller_whose_request_ended_is_refused_the_restore_lock_with_that_instead_of_asking_again() {
    let (pools, _) = tiered_node(2).await;
    let ended = Ctx::background().child();
    ended.cancel();

    let failure = pools.take_restore_owner(&ended, version(), None).await.err().expect("the request is over");

    assert!(s3lite_ctx::is_canceled(&failure), "{failure:#}");
}
