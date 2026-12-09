use super::*;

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
