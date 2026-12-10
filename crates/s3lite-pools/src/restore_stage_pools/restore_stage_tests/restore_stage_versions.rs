use super::*;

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
