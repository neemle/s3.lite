//! The arms of a delete that the ordinary paths never take: what a still-pending purge marks, what a move without a marker
//! means, how an expiry the pools approved is re-checked on the set, and when the set may not guard it at all.
use crate::erasure_object::delete_target::DeleteTarget;
use crate::erasure_object::expiry_rules::ExpiryRules;
use crate::erasure_object::object_deletion::ObjectDeletion;
use crate::internal::bucket::lifecycle;
use crate::internal::bucket::object::lock as objectlock;
use crate::object_version_revision_tests::object_info;
use crate::restore_generation_tests::lifecycle_policy;
use crate::restore_generation_tests::{erasure_set, erasure_set_with_version};
use crate::*;
use std::sync::Arc;

const NAMED: &str = "44444444-4444-4444-8444-444444444444";
const OLD: &str = "2020-01-01T00:00:00Z";
const TRANSITION_ONLY: &str = "<Transition><Days>1</Days><StorageClass>COLD</StorageClass></Transition>";
const EXPIRE: &str = "<Expiration><Days>1</Days></Expiration>";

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

fn held<'a>(set: &'a ErasureObjects, options: ObjectOptions) -> ObjectDeletion<'a> {
    ObjectDeletion {
        erasure_objects: set,
        bucket: "reports",
        object: "report.csv",
        options,
        rules: None,
        storage_disks: set.get_disks(),
        checked_expiry: false,
    }
}

fn guarded<'a>(set: &'a ErasureObjects, options: ObjectOptions, checked_expiry: bool) -> ObjectDeletion<'a> {
    ObjectDeletion {
        erasure_objects: set,
        bucket: "reports",
        object: "report.csv",
        options,
        rules: Some(ExpiryRules { lifecycle: rule(EXPIRE), retention: objectlock::Retention { lock_enabled: true, ..Default::default() }, replication: None }),
        storage_disks: set.get_disks(),
        checked_expiry,
    }
}

/// The version the delete found on the drives, with a legal hold the set itself reads as off.
fn held_off(marker: bool) -> DeleteTarget {
    let hold_stamp = format!("{RESERVED_METADATA_PREFIX}{}", OBJECT_LOCK_LEGAL_HOLD_TIMESTAMP);
    let stored = ObjectInfo {
        version_id: NAMED.into(),
        delete_marker: marker,
        user_defined: [(objectlock::AMZ_OBJECT_LOCK_LEGAL_HOLD.to_string(), "OFF".to_string()), (hold_stamp, OLD.into())].into_iter().collect(),
        ..Default::default()
    };
    DeleteTarget { info: stored, error: None, version_found: true }
}

fn named_version_options() -> ObjectOptions {
    let mut options = ObjectOptions::default();
    options.version_id = NAMED.into();
    options
}

#[test]
fn a_permanent_delete_whose_purge_is_still_pending_is_not_marked_for_replication_again() {
    let set = erasure_set(Vec::new());
    let mut options = named_version_options();
    options.delete_replication.version_purge_status_internal = "PENDING".into();

    let mode = held(&set, options).delete_mode(&held_off(true));
    assert!(mode.mark_delete, "a purge still pending orders nothing, so the version stays marked");
    assert!(!mode.delete_marker, "the stored version is not a marker this delete has to leave behind");
}

#[test]
fn a_data_movement_of_a_version_that_carries_no_marker_leaves_the_marker_alone() {
    let set = erasure_set(Vec::new());
    let mut moving = named_version_options();
    moving.data_movement = true;
    let moved = held(&set, moving.clone()).delete_mode(&held_off(true));

    let mut marker_move = moving.clone();
    marker_move.delete_marker = true;
    let marked = held(&set, marker_move).delete_mode(&held_off(true));

    assert_eq!(moved.delete_marker, false, "a plain move writes no marker of its own");
    assert!(marked.delete_marker, "a move that carries a marker still writes it");
    assert!(marked.mark_delete, "a moved marker with its own id is kept for a retry");
}

#[tokio::test]
async fn an_expiry_the_pools_approved_is_rechecked_against_the_protection_they_read() {
    let set = erasure_set(Vec::new());
    let mut options = named_version_options();
    options.expiration.expire = true;
    options.expiration.checked_all_pools = true;

    guarded(&set, options.clone(), true).check_expiry_still_due(&held_off(false)).await.unwrap();

    options.expiration.approved_protection = ObjectLockState { legal_hold: "ON".into(), legal_hold_timestamp: "2999-01-01T00:00:00Z".into(), ..Default::default() };
    let error = guarded(&set, options.clone(), true).check_expiry_still_due(&held_off(false)).await.unwrap_err();
    assert!(
        matches!(error.downcast_ref::<LifecycleError>(), Some(LifecycleError::LifecycleNotApplicable)),
        "the pools approved a hold the set does not see, so the set keeps the version: {error:#}"
    );

    let unguarded = guarded(&set, options, false).check_expiry_still_due(&held_off(false)).await;
    assert!(unguarded.is_ok(), "a delete the pools did not guard re-reads nothing and goes ahead");
}

#[tokio::test]
async fn a_rule_that_only_moves_the_object_refuses_a_permanent_delete() {
    let set = erasure_set(Vec::new());
    let deletion = ObjectDeletion {
        erasure_objects: &set,
        bucket: "reports",
        object: "report.csv",
        options: named_version_options(),
        rules: Some(ExpiryRules { lifecycle: rule(TRANSITION_ONLY), retention: objectlock::Retention::default(), replication: None }),
        storage_disks: set.get_disks(),
        checked_expiry: false,
    };

    let error = deletion.check_expiry_still_due(&held_off(false)).await.unwrap_err();
    assert!(
        matches!(error.downcast_ref::<LifecycleError>(), Some(LifecycleError::LifecycleNotApplicable)),
        "the rule asks for a transition, not for the removal the caller queued: {error:#}"
    );
}

#[tokio::test]
async fn an_evaluator_that_replicates_nothing_leaves_the_delete_unreplicated() {
    let stored = object_info();
    let set = erasure_set_with_version(&stored);
    let mut options = ObjectOptions::default();
    options.eval_metadata_fn = Some(Arc::new(move |info, _error| Box::pin(async move { (info, ReplicateDecision::default(), None) })));

    let mut deletion = held(&set, options);
    let mut target = DeleteTarget {
        info: stored.to_object_info(&NoDecrypter, "reports", "report.csv", false),
        error: None,
        version_found: true,
    };
    deletion.evaluate_metadata(&mut target).await.unwrap();

    assert!(target.info.replication_decision.is_empty(), "no target was chosen, so nothing is recorded: {:?}", target.info.replication_decision);
    assert!(deletion.options.delete_replication.replicate_decision_str.is_empty());
}

#[tokio::test]
async fn the_all_pools_guard_of_an_expiry_is_only_taken_for_a_version_the_pools_checked() {
    let set = erasure_set(Vec::new());
    lifecycle_policy::install(&set, Some(rule(EXPIRE)));

    let mut checked = ObjectOptions::default();
    checked.version_id = NAMED.into();
    checked.expiration.expire = true;
    checked.expiration.checked_all_pools = true;
    let deletion = ObjectDeletion::new(&set, "reports", "report.csv", checked.clone()).await.unwrap();
    assert!(deletion.checked_expiry, "the pools checked this version across every pool");

    let mut restored = checked.clone();
    restored.transition.expire_restored = true;
    let deletion = ObjectDeletion::new(&set, "reports", "report.csv", restored).await.unwrap();
    assert!(!deletion.checked_expiry, "a restored copy expiring is never an all-pools version purge");

    let mut unversioned = checked.clone();
    unversioned.version_id = String::new();
    let deletion = ObjectDeletion::new(&set, "reports", "report.csv", unversioned).await.unwrap();
    assert!(!deletion.checked_expiry, "the pools can only have checked a version the caller names");
}