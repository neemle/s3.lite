use super::*;

#[tokio::test]
async fn an_unaddressed_delete_checks_the_protection_of_the_null_version_it_overwrites() {
    let stored = object_info();
    let set = erasure_set_with_version(&stored);
    let mut options = ObjectOptions::default();
    options.refuse_locked_overwrite = true;
    let target = DeleteTarget {
        info: stored.to_object_info(&NoDecrypter, "reports", "report.csv", false),
        error: None,
        version_found: true,
    };

    let (info, error) = held(&set, options).protected_view(&target).await.unwrap();
    assert_ne!(info.version_id, stored.version_id, "the protection is read for the null version the delete overwrites");
    assert!(error.is_some(), "these drives hold no null version: {info:?}");
}

#[tokio::test]
async fn an_unaddressed_delete_that_cannot_read_the_null_version_loses_write_quorum() {
    let stored = object_info();
    let set = erasure_set(vec![None, None, None, None]);
    let mut options = ObjectOptions::default();
    options.refuse_locked_overwrite = true;
    let target = DeleteTarget {
        info: stored.to_object_info(&NoDecrypter, "reports", "report.csv", false),
        error: None,
        version_found: true,
    };

    let error = held(&set, options.clone()).protected_view(&target).await.unwrap_err();
    assert!(
        s3lite_errkit::find::<_, InsufficientWriteQuorum>(&error).is_some(),
        "the set heals the null version instead of overwriting what it cannot read: {error:#}"
    );

    // The same refusal ends the lock check of the delete: the protection of the version it is
    // about to overwrite cannot be read, so the delete does not go ahead.
    let error = held(&set, options).check_locked_overwrite(&target).await.unwrap_err();
    assert!(
        s3lite_errkit::find::<_, InsufficientWriteQuorum>(&error).is_some(),
        "the lock check reports the lost quorum as it is: {error:#}"
    );
}

#[tokio::test]
async fn a_delete_whose_latest_is_already_the_null_version_needs_no_second_look() {
    let set = erasure_set(Vec::new());
    let mut options = ObjectOptions::default();
    options.refuse_locked_overwrite = true;
    let target = DeleteTarget {
        info: ObjectInfo {
            bucket: "reports".into(),
            name: "report.csv".into(),
            version_id: NULL_VERSION_ID.into(),
            ..Default::default()
        },
        error: None,
        version_found: true,
    };

    let (info, error) = held(&set, options).protected_view(&target).await.unwrap();
    assert_eq!(info.version_id, NULL_VERSION_ID, "the null version is the one the delete overwrites");
    assert!(error.is_none(), "the lookup answered: {error:?}");
}

#[tokio::test]
async fn a_suspended_bucket_marks_the_null_version_of_a_stored_object_as_removed() {
    let stored = object_info();
    let set = erasure_set_with_version(&stored);
    let mut options = ObjectOptions::default();
    options.version_suspended = true;

    let info = set.delete_object("reports", "report.csv", options).await.unwrap();
    assert!(info.delete_marker, "a suspended bucket leaves a delete marker behind");
    assert_eq!(info.version_id, NULL_VERSION_ID, "the marker of a suspended bucket is the null version");
}

#[tokio::test]
async fn a_rule_that_tiers_a_non_current_version_refuses_the_delete() {
    let stored = object_info();
    let set = erasure_set_with_version(&stored);
    lifecycle_policy::install(&set, Some(rule(TIER_OLD_VERSION)));
    let mut options = ObjectOptions::default();
    options.expiration.expire = true;
    options.version_id = stored.version_id.clone();

    let deletion = ObjectDeletion::new(&set, "reports", "report.csv", options).await.unwrap();
    let mut target = deletion.look_up().await.unwrap();
    // The pools hand the expiry of an older version over with its place in the chain.
    target.info.is_latest = false;
    target.info.successor_mod_time = Timestamp::from_secs_nanos(1_650_000_000, 0);
    let error = deletion.check_expiry_still_due(&target).await.unwrap_err();
    assert!(
        matches!(error.downcast_ref::<LifecycleError>(), Some(LifecycleError::LifecycleNotApplicable)),
        "the rule tiers the older version, it does not expire it: {error:#}"
    );
    let current = set.get_object_info("reports", "report.csv", ObjectOptions::default()).await.unwrap();
    assert_eq!(current.version_id, stored.version_id, "the refused tiering leaves the version alone");
}

#[test]
fn a_delete_that_only_removes_the_replica_of_a_version_marks_nothing_here() {
    let stored = object_info();
    let set = erasure_set(Vec::new());
    let target = DeleteTarget {
        info: stored.to_object_info(&NoDecrypter, "reports", "report.csv", true),
        error: None,
        version_found: true,
    };
    let mut options = ObjectOptions::default();
    options.version_id = stored.version_id.clone();
    options.set_replica_status(replication::REPLICA.clone());

    let mode = held(&set, options).delete_mode(&target);
    assert!(!mode.mark_delete, "a version that is only a replica of another site is not marked deleted here");
}

#[tokio::test]
async fn a_delete_without_a_marker_and_a_new_marker_leave_the_named_marker_alone() {
    let mut locked = object_info();
    locked.metadata.insert(objectlock::AMZ_OBJECT_LOCK_LEGAL_HOLD.into(), "ON".into());
    let set = erasure_set_with_version(&locked);
    let target = DeleteTarget {
        info: locked.to_object_info(&NoDecrypter, "reports", "report.csv", true),
        error: None,
        version_found: true,
    };

    // A version delete carries no marker, so the check of the marker of a named version never runs.
    let mut no_marker = ObjectOptions::default();
    no_marker.refuse_locked_overwrite = true;
    no_marker.version_id = locked.version_id.clone();
    held(&set, no_marker).check_locked_overwrite(&target).await.unwrap();

    // A marker with no version id names nothing: it replaces no stored version.
    let mut new_marker = ObjectOptions::default();
    new_marker.refuse_locked_overwrite = true;
    new_marker.delete_marker = true;
    held(&set, new_marker).check_locked_overwrite(&target).await.unwrap();
}

#[tokio::test]
async fn a_restore_expiry_refuses_a_replacement_delete_marker() {
    // The lifecycle queue addressed a version whose restored copy is due. A delete marker now
    // stands in its place: it carries no restored copy, and a marker read this way never
    // authorizes the cache cleanup of the expiry.
    let mut marker = object_info();
    marker.deleted = true;
    let set = erasure_set_with_version(&marker);

    let mut options = ObjectOptions::default();
    options.transition.expire_restored = true;
    options.version_id = marker.version_id.clone();
    let deletion = held(&set, options);

    let target = DeleteTarget {
        info: marker.to_object_info(&NoDecrypter, "reports", "report.csv", true),
        error: None,
        version_found: true,
    };
    let error = deletion.check_restored_expiry(&target).await.unwrap_err();
    assert!(
        matches!(error.downcast_ref::<LifecycleError>(), Some(LifecycleError::LifecycleNotApplicable)),
        "the expiry says it does not apply instead of expiring the marker: {error:#}"
    );
}

#[tokio::test]
async fn an_expiry_with_an_authorizer_of_its_own_is_handed_the_lost_read_quorum_of_the_null_version() {
    // The batch expiry deletes through a retention authorizer it supplies itself and never asks
    // the set to refuse a locked overwrite. So the set does not answer with a lost write quorum
    // here: it hands the authorizer what it read of the null version and the error over it, and
    // the authorizer decides.
    let stored = object_info();
    let set = erasure_set(vec![None, None, None, None]);
    let asked = Arc::new(AtomicBool::new(false));
    let asked_inside = asked.clone();
    let mut options = ObjectOptions::default();
    options.set_eval_retention_bypass_fn(Arc::new(move |stored, lookup_error| {
        asked_inside.store(true, Ordering::Relaxed);
        let error = lookup_error.expect("the set hands over the error of the null-version lookup");
        assert!(
            s3lite_errkit::find::<_, InsufficientReadQuorum>(&error).is_some(),
            "the authorizer sees that the null version could not be read: {error:#}"
        );
        let _ = stored;
        Box::pin(async { Ok(()) })
    }));
    let target = DeleteTarget {
        info: stored.to_object_info(&NoDecrypter, "reports", "report.csv", false),
        error: None,
        version_found: true,
    };

    held(&set, options).check_locked_overwrite(&target).await.unwrap();
    assert!(asked.load(Ordering::Relaxed), "the authorizer of the delete was asked");
}
