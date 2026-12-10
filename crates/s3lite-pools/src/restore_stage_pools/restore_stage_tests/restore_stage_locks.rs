use super::*;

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
