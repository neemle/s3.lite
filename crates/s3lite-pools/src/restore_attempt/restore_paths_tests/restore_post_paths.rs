use super::*;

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
