use super::*;

#[tokio::test]
async fn a_delete_that_is_not_a_purge_reports_the_lookup_answer_as_it_is() {
    let set = erasure_set(vec![unreadable_drive(), unreadable_drive(), absent_drive(), absent_drive()]);

    // A delete marker is never a purge of the version it names, so the set is not asked.
    let mut marker = ObjectOptions::default();
    marker.version_id = PURGED_VERSION.into();
    marker.delete_marker = true;
    let reported = held(&set, marker).reject_missing(anyhow::Error::new(StorageError::FileVersionNotFound)).await;
    assert!(s3lite_errkit::has(&reported, &StorageError::FileVersionNotFound), "{reported:#}");

    // A purge whose lookup failed for a reason other than absence asks nothing of the drives.
    let mut purge = ObjectOptions::default();
    purge.version_id = PURGED_VERSION.into();
    let unreadable: Error = InsufficientReadQuorum::default().into();
    let reported = held(&set, purge).reject_missing(unreadable).await;
    assert!(s3lite_errkit::find::<_, InsufficientReadQuorum>(&reported).is_some(), "{reported:#}");
}

#[tokio::test]
async fn an_unreadable_object_is_removed_blindly_only_when_nothing_has_to_be_read_first() {
    let stored = object_info();
    let set = erasure_set_with_version(&stored);
    let quorum_loss: Error = InsufficientReadQuorum::default().into();

    assert!(
        held(&set, ObjectOptions::default()).blind_delete_allowed(&quorum_loss).unwrap(),
        "every drive answers, so the set may still remove what it cannot read"
    );

    let drive_full: Error = StorageError::DiskFull.into();
    assert!(
        !held(&set, ObjectOptions::default()).blind_delete_allowed(&drive_full).unwrap(),
        "a lookup that failed for another reason is not a lost read quorum"
    );

    let mut restored = ObjectOptions::default();
    restored.transition.expire_restored = true;
    let error = held(&set, restored).blind_delete_allowed(&quorum_loss).unwrap_err();
    assert!(
        s3lite_errkit::find::<_, InsufficientWriteQuorum>(&error).is_some(),
        "a restored copy expires only against metadata it can read: {error:#}"
    );

    let mut versioned = ObjectOptions::default();
    versioned.versioned = true;
    let error = held(&set, versioned).blind_delete_allowed(&quorum_loss).unwrap_err();
    assert!(
        s3lite_errkit::find::<_, InsufficientWriteQuorum>(&error).is_some(),
        "a versioned delete must see the version it removes: {error:#}"
    );

    let mut locked = ObjectOptions::default();
    locked.refuse_locked_overwrite = true;
    let error = held(&set, locked).blind_delete_allowed(&quorum_loss).unwrap_err();
    assert!(
        s3lite_errkit::find::<_, InsufficientWriteQuorum>(&error).is_some(),
        "retention cannot be checked over an unreadable object: {error:#}"
    );

    // An expiry the pools approved with every pool guards the protection it read there.
    let checked = ObjectDeletion {
        erasure_objects: &set,
        bucket: "reports",
        object: "report.csv",
        options: ObjectOptions::default(),
        rules: None,
        storage_disks: set.get_disks(),
        checked_expiry: true,
    };
    let error = checked.blind_delete_allowed(&quorum_loss).unwrap_err();
    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(&error).is_some(), "{error:#}");

    // Half of the drives are gone: there is no write quorum to remove anything with.
    let half_gone = erasure_set(vec![absent_drive(), absent_drive(), None, None]);
    let error = held(&half_gone, ObjectOptions::default()).blind_delete_allowed(&quorum_loss).unwrap_err();
    assert!(
        s3lite_errkit::find::<_, InsufficientWriteQuorum>(&error).is_some(),
        "the set queues a heal instead of deleting blindly: {error:#}"
    );
}

#[tokio::test]
async fn moving_a_null_marker_replaces_it_while_a_marker_with_an_id_is_kept() {
    let stored = object_info();
    let set = erasure_set_with_version(&stored);
    let target = DeleteTarget {
        info: stored.to_object_info(&NoDecrypter, "reports", "report.csv", true),
        error: None,
        version_found: true,
    };

    let mut moved_null = ObjectOptions::default();
    moved_null.data_movement = true;
    moved_null.delete_marker = true;
    moved_null.version_id = NULL_VERSION_ID.into();
    let mode = held(&set, moved_null).delete_mode(&target);
    assert!(mode.delete_marker, "the move carries a delete marker");
    assert!(!mode.mark_delete, "a moved null marker replaces the null version instead of marking it");

    let mut moved_named = ObjectOptions::default();
    moved_named.data_movement = true;
    moved_named.delete_marker = true;
    moved_named.version_id = stored.version_id.clone();
    let mode = held(&set, moved_named).delete_mode(&target);
    assert!(mode.mark_delete, "a moved marker with its own id is kept, so a retry does not purge it");
}

#[test]
fn the_removal_record_carries_the_given_time_and_may_skip_the_free_version() {
    let set = erasure_set(Vec::new());
    let given_time = Timestamp::from_secs_nanos(1_650_000_000, 0);
    let mut options = ObjectOptions::default();
    options.versioned = true;
    options.m_time = given_time;
    options.skip_free_version = true;

    let record = held(&set, options).removal_file_info(&DeleteMode { mark_delete: true, delete_marker: true }, true);
    assert_eq!(record.mod_time, given_time, "the clock of the caller stamps the removal");
    assert!(record.mark_deleted && record.deleted, "the version is marked and the marker is written");
    assert!(!record.version_id.is_empty(), "a marker for the null version gets an id of its own");
    assert!(
        record.metadata.keys().any(|key| key.ends_with("tier-skip-fvid")),
        "the removal does not renew the free version of the object: {:?}",
        record.metadata.keys().collect::<Vec<_>>()
    );

    let mut renewed = ObjectOptions::default();
    renewed.versioned = true;
    let record = held(&set, renewed).removal_file_info(&DeleteMode { mark_delete: true, delete_marker: true }, true);
    assert!(
        !record.metadata.keys().any(|key| key.ends_with("tier-skip-fvid")),
        "an ordinary removal renews the free version"
    );
    assert_ne!(record.mod_time, Timestamp::default(), "without a given time the clock of the set stamps it");
}

#[tokio::test]
async fn an_expiry_the_pools_approved_against_every_pool_removes_the_version_it_named() {
    let stored = object_info();
    let set = erasure_set_with_version(&stored);
    lifecycle_policy::install(&set, Some(rule(ALL_VERSIONS)));
    let mut options = ObjectOptions::default();
    options.expiration.expire = true;
    options.expiration.checked_all_pools = true;
    options.version_id = stored.version_id.clone();

    let info = set.delete_object("reports", "report.csv", options).await.unwrap();
    assert_eq!(info.version_id, stored.version_id, "the version the pools approved is the version removed");
    let error = set.get_object_info("reports", "report.csv", ObjectOptions::default()).await.unwrap_err();
    assert!(is_err_object_not_found(&error), "the version is gone: {error:#}");
}

#[tokio::test]
async fn an_expiry_the_pools_approved_refuses_a_version_a_legal_hold_now_protects() {
    let mut stored = object_info();
    stored.metadata.insert(objectlock::AMZ_OBJECT_LOCK_LEGAL_HOLD.into(), "ON".into());
    let set = erasure_set_with_version(&stored);
    lifecycle_policy::install_with_lock(&set, Some(rule(ALL_VERSIONS)), true);
    let mut options = ObjectOptions::default();
    options.expiration.expire = true;
    options.expiration.checked_all_pools = true;
    options.version_id = stored.version_id.clone();

    let deletion = ObjectDeletion::new(&set, "reports", "report.csv", options).await.unwrap();
    assert!(deletion.checked_expiry, "the pools checked this expiry against every pool");
    let target = deletion.look_up().await.unwrap();
    let error = deletion.check_expiry_still_due(&target).await.unwrap_err();
    assert!(
        matches!(error.downcast_ref::<LifecycleError>(), Some(LifecycleError::LifecycleNotApplicable)),
        "the hold the set reads protects the version: {error:#}"
    );
}

#[tokio::test]
async fn an_expiry_of_an_object_the_set_cannot_find_is_not_a_refusal_of_the_rules() {
    let set = erasure_set(vec![absent_drive(), absent_drive(), absent_drive(), absent_drive()]);
    lifecycle_policy::install(&set, Some(rule(ONE_VERSION)));
    let mut options = ObjectOptions { versioned: true, delete_marker: true, ..Default::default() };
    options.expiration.expire = true;

    let deletion = ObjectDeletion::new(&set, "reports", "report.csv", options).await.unwrap();
    let target = deletion.look_up().await.unwrap();
    assert!(target.error.is_some(), "the object the marker replaces is not on the drives");
    deletion.check_expiry_still_due(&target).await.unwrap();
}

#[tokio::test]
async fn a_rule_that_only_transitions_the_object_refuses_the_delete() {
    let stored = object_info();
    let set = erasure_set_with_version(&stored);
    lifecycle_policy::install(&set, Some(rule(TRANSITION_ONLY)));
    let mut options = ObjectOptions::default();
    options.expiration.expire = true;

    let deletion = ObjectDeletion::new(&set, "reports", "report.csv", options).await.unwrap();
    let target = deletion.look_up().await.unwrap();
    let error = deletion.check_expiry_still_due(&target).await.unwrap_err();
    assert!(
        matches!(error.downcast_ref::<LifecycleError>(), Some(LifecycleError::LifecycleNotApplicable)),
        "the rule tiers the object, it does not expire it: {error:#}"
    );
    let current = set.get_object_info("reports", "report.csv", ObjectOptions::default()).await.unwrap();
    assert_eq!(current.version_id, stored.version_id, "the refused delete leaves the version alone");
}

#[tokio::test]
async fn a_marker_that_names_a_stored_version_replaces_it_only_when_nothing_protects_it() {
    let stored = object_info();
    let set = erasure_set_with_version(&stored);
    let mut options = ObjectOptions::default();
    options.refuse_locked_overwrite = true;
    options.delete_marker = true;
    options.version_id = stored.version_id.clone();
    let target = DeleteTarget {
        info: stored.to_object_info(&NoDecrypter, "reports", "report.csv", true),
        error: None,
        version_found: true,
    };

    held(&set, options.clone()).check_locked_overwrite(&target).await.unwrap();

    let mut held_down = object_info();
    held_down.metadata.insert(objectlock::AMZ_OBJECT_LOCK_LEGAL_HOLD.into(), "ON".into());
    let locked_set = erasure_set_with_version(&held_down);
    let locked_target = DeleteTarget {
        info: held_down.to_object_info(&NoDecrypter, "reports", "report.csv", true),
        error: None,
        version_found: true,
    };
    let error = held(&locked_set, options.clone()).check_locked_overwrite(&locked_target).await.unwrap_err();
    assert!(
        error.downcast_ref::<ObjectLocked>().is_some(),
        "the marker may not replace a version under a legal hold: {error:#}"
    );

    // A lookup that failed for another reason is reported as it is.
    let failing = DeleteTarget {
        info: ObjectInfo::default(),
        error: Some(s3lite_errkit::Shared::new(StorageError::DiskFull.into())),
        version_found: false,
    };
    let error = held(&set, options).check_locked_overwrite(&failing).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::DiskFull), "the set could not read the version: {error:#}");
}
