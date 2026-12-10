use super::*;

#[test]
fn the_refusal_of_an_expiry_names_the_target_the_client_addressed() {
    let set = erasure_set(Vec::new());
    let mut options = ObjectOptions::default();
    options.expiration.expire = true;

    let error = held(&set, options.clone()).refused_expiry("");
    assert!(
        matches!(error.downcast_ref::<LifecycleError>(), Some(LifecycleError::LifecycleNotApplicable)),
        "an expiry the rules do not allow says so: {error:#}"
    );

    options.transition.expire_restored = true;
    let error = held(&set, options.clone()).refused_expiry("11111111-1111-4111-8111-111111111111");
    assert!(s3lite_errkit::find::<_, VersionNotFound>(&error).is_some(), "the queued version is gone: {error:#}");

    let error = held(&set, options).refused_expiry("");
    assert!(s3lite_errkit::find::<_, ObjectNotFound>(&error).is_some(), "the object itself is gone: {error:#}");
}

#[tokio::test]
async fn a_prefix_lookup_that_failed_for_another_reason_is_reported_as_it_is() {
    let set = erasure_set(Vec::new());
    let deletion = held(&set, ObjectOptions::default());

    let absent: Error = StorageError::FileNotFound.into();
    let reported = deletion.prefix_lookup_error(absent);
    assert!(s3lite_errkit::has(&reported, &StorageError::FileNotFound), "{reported:#}");

    let quorum_loss: Error = InsufficientReadQuorum::default().into();
    let reported = deletion.prefix_lookup_error(quorum_loss);
    assert!(
        s3lite_errkit::find::<_, InsufficientWriteQuorum>(&reported).is_some(),
        "an unreadable object is not deleted blindly: {reported:#}"
    );
}

#[tokio::test]
async fn a_prefix_expiry_that_found_a_delete_marker_still_removes_the_prefix() {
    let mut marker = object_info();
    marker.deleted = true;
    let set = erasure_set_with_version(&marker);
    lifecycle_policy::install(&set, Some(rule(ALL_VERSIONS)));

    let info = set.delete_object("reports", "report.csv", prefix_expiry()).await.unwrap();
    assert!(info.name.is_empty(), "a prefix delete answers nothing about one version");
    let error = set.get_object_info("reports", "report.csv", ObjectOptions::default()).await.unwrap_err();
    assert!(is_err_object_not_found(&error), "the whole prefix is gone: {error:#}");
}

#[tokio::test]
async fn a_prefix_expiry_is_refused_when_the_rule_no_longer_expires_every_version() {
    let stored = object_info();
    let set = erasure_set_with_version(&stored);
    lifecycle_policy::install(&set, Some(rule(ONE_VERSION)));

    let error = set.delete_object("reports", "report.csv", prefix_expiry()).await.unwrap_err();
    assert!(
        matches!(error.downcast_ref::<LifecycleError>(), Some(LifecycleError::LifecycleNotApplicable)),
        "the object changed since the rule was evaluated: {error:#}"
    );
    let current = set.get_object_info("reports", "report.csv", ObjectOptions::default()).await.unwrap();
    assert_eq!(current.version_id, stored.version_id, "the refused expiry leaves the version alone");
}

#[tokio::test]
async fn a_prefix_expiry_deletes_when_the_rule_still_expires_every_version() {
    let stored = object_info();
    let set = erasure_set_with_version(&stored);
    lifecycle_policy::install(&set, Some(rule(ALL_VERSIONS)));

    let info = set.delete_object("reports", "report.csv", prefix_expiry()).await.unwrap();
    assert!(info.name.is_empty());
    let error = set.get_object_info("reports", "report.csv", ObjectOptions::default()).await.unwrap_err();
    assert!(is_err_object_not_found(&error), "{error:#}");
}

#[tokio::test]
async fn a_prefix_expiry_of_an_object_no_quorum_can_read_reports_a_lost_write_quorum() {
    let set = erasure_set(vec![None, None, None, None]);
    lifecycle_policy::install(&set, Some(rule(ALL_VERSIONS)));

    let error = set.delete_object("reports", "report.csv", prefix_expiry()).await.unwrap_err();
    assert!(
        s3lite_errkit::find::<_, InsufficientWriteQuorum>(&error).is_some(),
        "the set queues a heal instead of deleting what it cannot read: {error:#}"
    );
}

#[tokio::test]
async fn a_restored_copy_cannot_expire_without_the_rules_it_was_queued_with() {
    let stored = object_info();
    let set = erasure_set_with_version(&stored);
    let mut options = ObjectOptions {
        versioned: true,
        version_id: stored.version_id.clone(),
        ..Default::default()
    };
    options.transition.expire_restored = true;

    let deletion = held(&set, options);
    let target = deletion.look_up().await.unwrap();
    let error = deletion.check_restored_expiry(&target).await.unwrap_err();
    assert!(
        matches!(error.downcast_ref::<LifecycleError>(), Some(LifecycleError::LifecycleNotApplicable)),
        "no rule was carried for this expiry: {error:#}"
    );
}

#[tokio::test]
async fn the_evaluator_of_a_delete_records_the_replication_it_asked_for() {
    let stored = object_info();
    let set = erasure_set_with_version(&stored);
    let mut expected = ReplicateDecision::default();
    expected.set(ReplicateTargetDecision {
        arn: "arn:s3lite:replication::1fa23619-0e84-4cd0-88d2-0479b1554e3f:reports".into(),
        replicate: true,
        ..Default::default()
    });
    let decision = expected.clone();
    let mut options = ObjectOptions::default();
    options.eval_metadata_fn = Some(Arc::new(move |stored, error| {
        assert!(error.is_none(), "the version is on the drives");
        let decision = decision.clone();
        Box::pin(async move { (stored, decision, None) })
    }));

    let mut deletion = held(&set, options);
    let mut target = DeleteTarget {
        info: stored.to_object_info(&NoDecrypter, "reports", "report.csv", false),
        error: None,
        version_found: true,
    };
    deletion.evaluate_metadata(&mut target).await.unwrap();

    assert_eq!(target.info.replication_decision, expected.string());
    assert_eq!(deletion.options.delete_replication.replicate_decision_str, expected.string());
}

#[tokio::test]
async fn an_expiry_over_a_bucket_whose_lifecycle_cannot_be_read_reports_the_outage() {
    let set = erasure_set(Vec::new());
    lifecycle_policy::install_failing(&set, StorageError::DiskFull);
    let mut options = ObjectOptions::default();
    options.expiration.expire = true;

    let Err(error) = ObjectDeletion::new(&set, "reports", "report.csv", options).await else {
        panic!("the bucket could not answer for its lifecycle rules");
    };
    assert!(
        s3lite_errkit::has(&error, &StorageError::DiskFull),
        "the bucket configuration could not be read, and that is the answer: {error:#}"
    );
}

#[tokio::test]
async fn an_expiry_over_a_bucket_whose_retention_cannot_be_read_reports_the_outage() {
    let set = erasure_set(Vec::new());
    lifecycle_policy::install_failing_lock(&set, StorageError::DiskFull);
    let mut options = ObjectOptions::default();
    options.expiration.expire = true;

    let Err(error) = ObjectDeletion::new(&set, "reports", "report.csv", options).await else {
        panic!("the bucket could not answer for its retention");
    };
    assert!(
        s3lite_errkit::has(&error, &StorageError::DiskFull),
        "the expiry reads the retention of the bucket before it removes anything, and an outage is the answer: {error:#}"
    );
}

#[tokio::test]
async fn an_expiry_over_a_bucket_whose_replication_cannot_be_read_reports_the_outage() {
    let set = erasure_set(Vec::new());
    lifecycle_policy::install_failing_replication(&set, StorageError::DiskFull);
    let mut options = ObjectOptions::default();
    options.expiration.expire = true;

    let Err(error) = ObjectDeletion::new(&set, "reports", "report.csv", options).await else {
        panic!("the bucket could not answer for its replication");
    };
    assert!(
        s3lite_errkit::has(&error, &StorageError::DiskFull),
        "an expiry must not remove a replicated version on a guess about its replication: {error:#}"
    );
}

// --- what the set may remove when it cannot read the object ---

#[test]
fn only_a_delete_that_names_nothing_targets_the_null_version() {
    let set = erasure_set(Vec::new());

    assert!(
        held(&set, ObjectOptions::default()).is_unaddressed_delete(),
        "a plain DELETE of an unversioned object removes the null version"
    );

    let mut named = ObjectOptions::default();
    named.version_id = PURGED_VERSION.into();
    assert!(!held(&set, named).is_unaddressed_delete(), "the client named the version it removes");

    let mut marker = ObjectOptions::default();
    marker.delete_marker = true;
    assert!(!held(&set, marker).is_unaddressed_delete(), "a delete marker is a version of its own");

    let mut versioned = ObjectOptions::default();
    versioned.versioned = true;
    assert!(!held(&set, versioned).is_unaddressed_delete(), "under versioning the null version is not the target");
}

#[tokio::test]
async fn a_purge_the_set_cannot_prove_absent_reports_the_verdict_of_the_set() {
    let set = erasure_set(vec![unreadable_drive(), unreadable_drive(), absent_drive(), absent_drive()]);
    let mut options = ObjectOptions::default();
    options.version_id = PURGED_VERSION.into();
    let deletion = held(&set, options);

    let reported = deletion.reject_missing(anyhow::Error::new(StorageError::FileVersionNotFound)).await;
    assert!(
        s3lite_errkit::find::<_, InsufficientWriteQuorum>(&reported).is_some(),
        "two drives say nothing about this version, so the purge is not acknowledged: {reported:#}"
    );
}

#[tokio::test]
async fn a_purge_every_drive_confirms_absent_keeps_the_answer_of_the_lookup() {
    let set = erasure_set(vec![absent_drive(), absent_drive(), absent_drive(), absent_drive()]);
    let mut options = ObjectOptions::default();
    options.version_id = PURGED_VERSION.into();
    let deletion = held(&set, options);

    let reported = deletion.reject_missing(anyhow::Error::new(StorageError::FileVersionNotFound)).await;
    assert!(
        s3lite_errkit::has(&reported, &StorageError::FileVersionNotFound),
        "the version is gone on every drive, so the lookup answer stands: {reported:#}"
    );
}
