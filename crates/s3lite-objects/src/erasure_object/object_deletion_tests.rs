//! What a set refuses when a lifecycle asks it to delete a prefix, and what it does instead.
use crate::erasure_object::delete_mode::DeleteMode;
use crate::erasure_object::delete_target::DeleteTarget;
use crate::erasure_object::object_deletion::ObjectDeletion;
use crate::internal::bucket::object::lock as objectlock;
use crate::internal::bucket::replication;
use crate::restore_generation_tests::drive::MetadataDrive;
use crate::internal::bucket::lifecycle;
use crate::object_version_revision_tests::object_info;
use crate::prelude::Error;
use crate::restore_generation_tests::lifecycle_policy;
use crate::restore_generation_tests::{erasure_set, erasure_set_with_version};
use crate::*;
use s3lite_time::Timestamp;
use std::sync::{atomic::{AtomicBool, Ordering}, Arc};

const ALL_VERSIONS: &str =
    "<Expiration><Days>1</Days><ExpiredObjectAllVersions>true</ExpiredObjectAllVersions></Expiration>";
const ONE_VERSION: &str = "<Expiration><Days>1</Days></Expiration>";
const TRANSITION_ONLY: &str = "<Transition><Days>1</Days><StorageClass>COLD</StorageClass></Transition>";
const TIER_OLD_VERSION: &str =
    "<NoncurrentVersionTransition><NoncurrentDays>1</NoncurrentDays><StorageClass>COLD</StorageClass></NoncurrentVersionTransition>";
const PURGED_VERSION: &str = "33333333-3333-4333-8333-333333333333";

/// A drive that answers for nothing about this object.
fn absent_drive() -> Option<Arc<dyn StorageAPI>> {
    Some(Arc::new(MetadataDrive::new(Err(StorageError::FileNotFound))))
}

/// A drive that does not even hold the bucket of the object.
fn unreadable_drive() -> Option<Arc<dyn StorageAPI>> {
    Some(Arc::new(MetadataDrive::new(Err(StorageError::VolumeNotFound))))
}

/// A lifecycle rule over the `report` prefix whose action the caller writes out.
fn rule(action: &str) -> lifecycle::Lifecycle {
    let xml = format!(
        concat!(
            "<LifecycleConfiguration><Rule><ID>expire-reports</ID><Status>Enabled</Status>",
            "<Filter><Prefix>report</Prefix></Filter>{}</Rule></LifecycleConfiguration>"
        ),
        action,
    );
    lifecycle::parse_lifecycle_config(xml.as_bytes()).unwrap()
}

fn prefix_expiry() -> ObjectOptions {
    let mut options = ObjectOptions { delete_prefix: true, ..Default::default() };
    options.expiration.expire = true;
    options
}

/// A deletion the pools handed over without an all-pools check and without rules of its own.
fn held<'a>(set: &'a ErasureObjects, options: ObjectOptions) -> ObjectDeletion<'a> {
    let storage_disks = set.get_disks();
    ObjectDeletion {
        erasure_objects: set,
        bucket: "reports",
        object: "report.csv",
        options,
        rules: None,
        storage_disks,
        checked_expiry: false,
    }
}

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
