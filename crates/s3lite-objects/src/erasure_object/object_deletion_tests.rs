//! What a set refuses when a lifecycle asks it to delete a prefix, and what it does instead.
use crate::erasure_object::delete_target::DeleteTarget;
use crate::erasure_object::object_deletion::ObjectDeletion;
use crate::internal::bucket::lifecycle;
use crate::object_version_revision_tests::object_info;
use crate::prelude::Error;
use crate::restore_generation_tests::lifecycle_policy;
use crate::restore_generation_tests::{erasure_set, erasure_set_with_version};
use crate::*;
use std::sync::Arc;

const ALL_VERSIONS: &str =
    "<Expiration><Days>1</Days><ExpiredObjectAllVersions>true</ExpiredObjectAllVersions></Expiration>";
const ONE_VERSION: &str = "<Expiration><Days>1</Days></Expiration>";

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
