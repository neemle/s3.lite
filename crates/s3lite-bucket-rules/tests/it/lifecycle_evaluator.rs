//! The multi-version evaluator (locks, replication, delete-all) and the choice between several due events.
use crate::common::{at, s3_doc};
use s3lite_bucket_rules::internal::bucket::lifecycle::{
    Action, DELETE_ACTION, DELETE_ALL_VERSIONS_ACTION, DELETE_RESTORED_ACTION,
    DELETE_RESTORED_VERSION_ACTION, DELETE_VERSION_ACTION, DEL_MARKER_DELETE_ALL_VERSIONS_ACTION,
    Evaluator, Event, Lifecycle, NONE_ACTION, ObjectOpts, TRANSITION_ACTION, TRANSITION_COMPLETE,
    TRANSITION_VERSION_ACTION, error, evaluator, expiration, new_evaluator, parse_lifecycle_config,
    transition, zero_time,
};
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_bucket_rules::internal::bucket::object::lock::{self, AMZ_OBJECT_LOCK_LEGAL_HOLD, AMZ_OBJECT_LOCK_MODE, AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE};
use s3lite_bucket_rules::internal::bucket::replication;
use s3lite_time::Timestamp;
use std::collections::HashMap;

fn lifecycle(rules: &str) -> Lifecycle {
    parse_lifecycle_config(s3_doc("LifecycleConfiguration", rules).as_bytes()).expect("a valid document")
}

fn rule(id: &str, actions: &str) -> String {
    format!("<Rule><ID>{id}</ID><Status>Enabled</Status>{actions}</Rule>")
}

fn latest() -> ObjectOpts {
    ObjectOpts {
        name: "a".into(),
        version_id: "v3".into(),
        mod_time: at(2024, 3, 1, 0, 0),
        is_latest: true,
        num_versions: 1,
        ..Default::default()
    }
}

/// A noncurrent version that became noncurrent on the given day of 2024.
fn noncurrent(version: &str, month: u32) -> ObjectOpts {
    ObjectOpts {
        version_id: version.into(),
        is_latest: false,
        mod_time: at(2023, 12, 1, 0, 0),
        successor_mod_time: at(2024, month, 1, 0, 0),
        ..latest()
    }
}

fn with_versions(mut versions: Vec<ObjectOpts>) -> Vec<ObjectOpts> {
    let count = versions.len() as isize;
    for version in &mut versions {
        version.num_versions = count;
    }
    versions
}

fn actions(events: &[Event]) -> Vec<Action> {
    events.iter().map(|event| event.action).collect()
}

fn locked_evaluator(lifecycle: Lifecycle) -> Evaluator {
    new_evaluator(lifecycle).with_lock_retention(Some(lock::Retention { lock_enabled: true, ..Default::default() }))
}

const NOW: fn() -> Timestamp = || at(2024, 6, 1, 0, 0);

#[test]
fn each_noncurrent_version_sees_how_many_newer_ones_were_spared() {
    let policy = lifecycle(&rule(
        "keep-two",
        "<NoncurrentVersionExpiration><NoncurrentDays>1</NoncurrentDays><NewerNoncurrentVersions>2</NewerNoncurrentVersions></NoncurrentVersionExpiration>",
    ));
    let versions = with_versions(vec![latest(), noncurrent("v2", 3), noncurrent("v1", 2), noncurrent("v0", 1)]);
    let events = new_evaluator(policy).eval(&versions, NOW());
    assert_eq!(actions(&events), vec![NONE_ACTION, NONE_ACTION, NONE_ACTION, DELETE_VERSION_ACTION]);
}

#[test]
fn delete_all_ends_the_evaluation_unless_the_bucket_is_locked() {
    let policy = lifecycle(&rule(
        "everything",
        "<Expiration><Days>1</Days><ExpiredObjectAllVersions>true</ExpiredObjectAllVersions></Expiration>",
    ));
    let versions = with_versions(vec![latest(), noncurrent("v2", 3)]);
    let events = new_evaluator(policy.clone()).eval(&versions, NOW());
    assert_eq!(actions(&events), vec![DELETE_ALL_VERSIONS_ACTION, NONE_ACTION], "the rest is not looked at");
    let events = locked_evaluator(policy.clone()).eval(&versions, NOW());
    assert_eq!(actions(&events), vec![NONE_ACTION, NONE_ACTION], "object lock forbids deleting all versions");
    let unlocked = new_evaluator(policy).with_lock_retention(Some(lock::Retention::default()));
    assert_eq!(actions(&unlocked.eval(&versions, NOW())), vec![DELETE_ALL_VERSIONS_ACTION, NONE_ACTION]);
}

fn lock_metadata(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
}

fn is_locked(evaluator: &Evaluator, pairs: &[(&str, &str)]) -> bool {
    evaluator.is_object_locked(&ObjectOpts { user_defined: lock_metadata(pairs), ..noncurrent("v1", 1) })
}

fn assert_legal_hold_locks(evaluator: &Evaluator) {
    assert!(is_locked(evaluator, &[("x-amz-object-lock-legal-hold", "ON")]), "a lower case key");
    assert!(is_locked(evaluator, &[(AMZ_OBJECT_LOCK_LEGAL_HOLD, "on")]), "the exact key, any case of the value");
    assert!(!is_locked(evaluator, &[(AMZ_OBJECT_LOCK_LEGAL_HOLD, "OFF")]));
}

fn assert_retention_locks(evaluator: &Evaluator) {
    let future = "2999-01-01T00:00:00Z";
    assert!(is_locked(evaluator, &[(AMZ_OBJECT_LOCK_MODE, "GOVERNANCE"), (AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, future)]));
    assert!(is_locked(evaluator, &[("X-AMZ-OBJECT-LOCK-MODE", "COMPLIANCE"), ("X-AMZ-OBJECT-LOCK-RETAIN-UNTIL-DATE", future)]));
    assert!(
        !is_locked(evaluator, &[(AMZ_OBJECT_LOCK_MODE, "GOVERNANCE"), (AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, "2001-01-01T00:00:00Z")]),
        "expired"
    );
    assert!(!is_locked(evaluator, &[(AMZ_OBJECT_LOCK_MODE, "GOVERNANCE")]), "no date");
    assert!(!is_locked(evaluator, &[(AMZ_OBJECT_LOCK_MODE, "NONE"), (AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, future)]), "unknown mode");
    assert!(!is_locked(evaluator, &[]));
}

#[test]
fn objects_under_legal_hold_or_retention_are_locked() {
    let evaluator = locked_evaluator(Lifecycle::default());
    assert_legal_hold_locks(&evaluator);
    assert_retention_locks(&evaluator);
    let marker = ObjectOpts {
        delete_marker: true,
        user_defined: lock_metadata(&[(AMZ_OBJECT_LOCK_LEGAL_HOLD, "ON")]),
        ..noncurrent("v1", 1)
    };
    assert!(!evaluator.is_object_locked(&marker), "a delete marker carries no lock");
}

#[test]
fn without_an_enabled_lock_nothing_is_locked() {
    let held = ObjectOpts { user_defined: lock_metadata(&[(AMZ_OBJECT_LOCK_LEGAL_HOLD, "ON")]), ..noncurrent("v1", 1) };
    assert!(!new_evaluator(Lifecycle::default()).is_object_locked(&held));
    let disabled = new_evaluator(Lifecycle::default()).with_lock_retention(Some(lock::Retention::default()));
    assert!(!disabled.is_object_locked(&held));
    assert!(locked_evaluator(Lifecycle::default()).is_object_locked(&held));
}

#[test]
fn locked_versions_survive_the_noncurrent_expiration() {
    let policy = lifecycle(&rule("old", "<NoncurrentVersionExpiration><NoncurrentDays>1</NoncurrentDays></NoncurrentVersionExpiration>"));
    let held = ObjectOpts { user_defined: lock_metadata(&[(AMZ_OBJECT_LOCK_LEGAL_HOLD, "ON")]), ..noncurrent("v2", 1) };
    let versions = with_versions(vec![latest(), held, noncurrent("v1", 1)]);
    let events = locked_evaluator(policy.clone()).eval(&versions, NOW());
    assert_eq!(actions(&events), vec![NONE_ACTION, NONE_ACTION, DELETE_VERSION_ACTION]);
    let unlocked = new_evaluator(policy).eval(&versions, NOW());
    assert_eq!(actions(&unlocked), vec![NONE_ACTION, DELETE_VERSION_ACTION, DELETE_VERSION_ACTION]);
}

const ARN: &str = "arn:minio:replication::6f1c1e5d-9a0e-4cf1-a2f7-3a63b7d6f001:dest";

fn replication_config(status: &str) -> replication::Config {
    let body = format!(
        "<Rule><ID>r</ID><Status>{status}</Status><Priority>1</Priority>\
         <DeleteMarkerReplication><Status>Enabled</Status></DeleteMarkerReplication>\
         <Filter><Prefix></Prefix></Filter><Destination><Bucket>{ARN}</Bucket></Destination></Rule>"
    );
    replication::parse_config(&mut s3_doc("ReplicationConfiguration", &body).as_bytes()).expect("a valid configuration")
}

#[test]
fn versions_waiting_for_a_replicated_purge_are_not_deleted() {
    let policy = lifecycle(&rule("old", "<NoncurrentVersionExpiration><NoncurrentDays>1</NoncurrentDays></NoncurrentVersionExpiration>"));
    let pending = ObjectOpts { version_purge_status: replication::VERSION_PURGE_PENDING.clone(), ..noncurrent("v2", 1) };
    let settled = noncurrent("v1", 1);
    let evaluator = new_evaluator(policy.clone()).with_replication_config(Some(replication_config("Enabled")));
    assert!(evaluator.is_pending_replication(&pending));
    assert!(!evaluator.is_pending_replication(&settled), "an empty purge status is nothing pending");
    let events = evaluator.eval(&with_versions(vec![latest(), pending.clone(), settled]), NOW());
    assert_eq!(actions(&events), vec![NONE_ACTION, NONE_ACTION, DELETE_VERSION_ACTION]);
    assert!(!new_evaluator(policy.clone()).is_pending_replication(&pending), "no replication configuration");
    let disabled = new_evaluator(policy).with_replication_config(Some(replication_config("Disabled")));
    assert!(!disabled.is_pending_replication(&pending), "no active rule");
}

#[test]
fn a_version_without_an_id_is_never_deleted() {
    let policy = lifecycle(&rule("old", "<NoncurrentVersionExpiration><NoncurrentDays>1</NoncurrentDays></NoncurrentVersionExpiration>"));
    let anonymous = ObjectOpts { version_id: String::new(), ..noncurrent("", 1) };
    let events = new_evaluator(policy).eval(&with_versions(vec![latest(), anonymous]), NOW());
    assert_eq!(events[1].action, NONE_ACTION);
    assert_eq!(events[1].rule_id, "old", "the event still names the rule that wanted the delete");
}

#[test]
fn evaluate_checks_the_version_count_and_uses_the_clock() {
    let policy = lifecycle(&rule("old", "<Expiration><Days>1</Days></Expiration>"));
    let evaluator = new_evaluator(policy);
    assert!(evaluator.evaluate(&[]).expect("nothing to evaluate").is_empty());
    let object = ObjectOpts { mod_time: at(2020, 1, 1, 0, 0), ..latest() };
    let wrong_count = ObjectOpts { num_versions: 3, ..object.clone() };
    let error = evaluator.evaluate(&[wrong_count]).expect_err("one version passed, three announced");
    assert!(error.to_string().contains("number of versions mismatch, expected 3, got 1"), "{error}");
    let events = evaluator.evaluate(&[object.clone()]).expect("consistent versions");
    assert_eq!(actions(&events), vec![DELETE_ACTION]);
    assert_eq!(evaluator.policy.evaluate(&object).action, DELETE_ACTION, "Lifecycle::evaluate reads the clock too");
}

fn upcoming(policy: &Lifecycle) -> Event {
    policy.eval(&ObjectOpts { mod_time: at(2024, 1, 1, 0, 0), ..latest() }, zero_time(), 0)
}

#[test]
fn expiration_wins_over_transition_when_both_are_due() {
    let transition = rule("move", "<Transition><Days>1</Days><StorageClass>COLD</StorageClass></Transition>");
    let expiration = rule("drop", "<Expiration><Days>1</Days></Expiration>");
    let object = ObjectOpts { mod_time: at(2024, 1, 1, 0, 0), ..latest() };
    for rules in [format!("{transition}{expiration}"), format!("{expiration}{transition}")] {
        let event = lifecycle(&rules).eval(&object, NOW(), 0);
        assert_eq!((event.action, event.rule_id.as_str()), (DELETE_ACTION, "drop"), "{rules}");
    }
}

#[test]
fn two_due_transitions_leave_one_transition() {
    let first = rule("first", "<Transition><Days>1</Days><StorageClass>A</StorageClass></Transition>");
    let second = rule("second", "<Transition><Days>2</Days><StorageClass>B</StorageClass></Transition>");
    let object = ObjectOpts { mod_time: at(2024, 1, 1, 0, 0), ..latest() };
    let event = lifecycle(&format!("{first}{second}")).eval(&object, NOW(), 0);
    assert_eq!(event.action, TRANSITION_ACTION);
    assert!(!event.storage_class.is_empty());
}

#[test]
fn the_upcoming_event_is_the_one_due_first() {
    let transition = rule("move", "<Transition><Days>30</Days><StorageClass>COLD</StorageClass></Transition>");
    let expiration = rule("drop", "<Expiration><Days>10</Days></Expiration>");
    for rules in [format!("{transition}{expiration}"), format!("{expiration}{transition}")] {
        let event = upcoming(&lifecycle(&rules));
        assert_eq!((event.action, event.rule_id.as_str()), (DELETE_ACTION, "drop"), "{rules}");
    }
    let late_expiration = rule("drop", "<Expiration><Days>60</Days></Expiration>");
    let event = upcoming(&lifecycle(&format!("{late_expiration}{transition}")));
    assert_eq!((event.action, event.rule_id.as_str()), (TRANSITION_ACTION, "move"));
}

#[test]
fn the_restore_expiry_and_the_delete_marker_rules_are_evaluated() {
    let policy = lifecycle(&rule("marker", "<Expiration><ExpiredObjectDeleteMarker>true</ExpiredObjectDeleteMarker></Expiration>"));
    let restored = ObjectOpts { restore_expires: at(2024, 5, 1, 0, 0), ..latest() };
    assert_eq!(policy.eval(&restored, NOW(), 0).action, DELETE_RESTORED_ACTION);
    let restored_version = ObjectOpts { restore_expires: at(2024, 5, 1, 0, 0), is_latest: false, ..latest() };
    assert_eq!(policy.eval(&restored_version, NOW(), 0).action, DELETE_RESTORED_VERSION_ACTION);
    let lone_marker = ObjectOpts { delete_marker: true, ..latest() };
    assert_eq!(policy.eval(&lone_marker, NOW(), 0).action, DELETE_VERSION_ACTION);
    let aged_markers = lifecycle(&rule("age", "<Expiration><Days>1</Days></Expiration>"));
    let old_marker = ObjectOpts { delete_marker: true, mod_time: at(2024, 1, 1, 0, 0), ..latest() };
    assert_eq!(aged_markers.eval(&old_marker, NOW(), 0).action, DELETE_VERSION_ACTION);
    assert_eq!(aged_markers.eval(&old_marker, at(2024, 1, 1, 12, 0), 0).action, NONE_ACTION, "the marker is not old enough yet");
}

#[test]
fn delete_marker_expiration_removes_a_latest_marker_with_its_versions() {
    let policy = lifecycle(&rule("marker", "<DelMarkerExpiration><Days>2</Days></DelMarkerExpiration>"));
    let marker = ObjectOpts { delete_marker: true, mod_time: at(2024, 1, 1, 0, 0), num_versions: 3, ..latest() };
    assert_eq!(policy.eval(&marker, NOW(), 0).action, DEL_MARKER_DELETE_ALL_VERSIONS_ACTION);
    assert_eq!(policy.eval(&marker, at(2024, 1, 2, 0, 0), 0).action, NONE_ACTION, "not due yet");
}

#[test]
fn transitions_of_noncurrent_versions_wait_for_their_age() {
    let policy = lifecycle(&rule(
        "cold",
        "<NoncurrentVersionTransition><NoncurrentDays>2</NoncurrentDays><StorageClass>COLD</StorageClass></NoncurrentVersionTransition>",
    ));
    let version = noncurrent("v1", 1);
    let event = policy.eval(&version, NOW(), 0);
    assert_eq!((event.action, event.storage_class.as_str()), (TRANSITION_VERSION_ACTION, "COLD"));
    assert_eq!(policy.eval(&version, at(2024, 1, 2, 0, 0), 0).action, NONE_ACTION);
    let done = ObjectOpts { transition_status: TRANSITION_COMPLETE.to_string(), ..noncurrent("v1", 1) };
    assert_eq!(policy.eval(&done, NOW(), 0).action, NONE_ACTION, "already transitioned");
    let immediate = lifecycle(&rule(
        "now",
        "<NoncurrentVersionTransition><NoncurrentDays>0</NoncurrentDays><StorageClass>COLD</StorageClass></NoncurrentVersionTransition>",
    ));
    assert_eq!(immediate.eval(&version, NOW(), 0).action, TRANSITION_VERSION_ACTION);
}

#[test]
fn current_transitions_follow_their_date_or_age() {
    let dated = lifecycle(&rule("date", "<Transition><Date>2024-02-01T00:00:00Z</Date><StorageClass>COLD</StorageClass></Transition>"));
    assert_eq!(dated.eval(&latest(), at(2024, 1, 15, 0, 0), 0).action, NONE_ACTION);
    assert_eq!(dated.eval(&latest(), NOW(), 0).action, TRANSITION_ACTION);
    let immediate = lifecycle(&rule("zero", "<Transition><Days>0</Days><StorageClass>COLD</StorageClass></Transition>"));
    assert_eq!(immediate.eval(&latest(), NOW(), 0).action, TRANSITION_ACTION);
    let done = ObjectOpts { transition_status: TRANSITION_COMPLETE.to_string(), ..latest() };
    assert_eq!(immediate.eval(&done, NOW(), 0).action, NONE_ACTION);
    let no_transition = lifecycle(&rule("none", "<Expiration><Days>400</Days></Expiration>"));
    assert_eq!(no_transition.eval(&latest(), NOW(), 0).action, NONE_ACTION);
}

fn headers_for(policy: &Lifecycle, object: &ObjectOpts) -> http::HeaderMap {
    let mut headers = http::HeaderMap::new();
    policy.set_prediction_headers(&mut headers, object);
    headers
}

fn only_value(headers: &http::HeaderMap) -> String {
    assert_eq!(headers.len(), 1, "{headers:?}");
    headers.values().next().expect("one header").to_str().expect("text").to_string()
}

#[test]
fn prediction_headers_announce_the_expiry_or_the_transition() {
    let object = ObjectOpts { mod_time: at(2024, 1, 1, 10, 0), ..latest() };
    let expiring = headers_for(&lifecycle(&rule("drop", "<Expiration><Days>5</Days></Expiration>")), &object);
    assert_eq!(only_value(&expiring), "expiry-date=\"Sun, 07 Jan 2024 00:00:00 GMT\", rule-id=\"drop\"");
    let moving = headers_for(
        &lifecycle(&rule("move", "<Transition><Days>5</Days><StorageClass>COLD</StorageClass></Transition>")),
        &object,
    );
    assert_eq!(only_value(&moving), "transition-date=\"Sun, 07 Jan 2024 00:00:00 GMT\", rule-id=\"move\"");
    assert!(headers_for(&lifecycle(&rule("none", "<Expiration><Days>5</Days></Expiration>")), &ObjectOpts { name: String::new(), ..object.clone() }).is_empty());
    assert_ne!(expiring.keys().next(), moving.keys().next(), "the two announcements use different headers");
}

#[test]
fn a_rule_id_that_is_no_header_value_sets_no_header() {
    let object = ObjectOpts { mod_time: at(2024, 1, 1, 10, 0), ..latest() };
    let policy = lifecycle(&rule("bad&#10;id", "<Expiration><Days>5</Days></Expiration>"));
    assert!(headers_for(&policy, &object).is_empty());
}

#[test]
fn an_earlier_due_event_wins_over_the_restore_expiry_that_is_due_now() {
    let policy = lifecycle(&rule("drop", "<Expiration><Days>1</Days></Expiration>"));
    let restored = ObjectOpts { mod_time: at(2024, 1, 1, 0, 0), restore_expires: at(2024, 5, 1, 0, 0), ..latest() };
    let event = policy.eval(&restored, NOW(), 0);
    assert_eq!((event.action, event.rule_id.as_str()), (DELETE_ACTION, "drop"));
}

#[test]
fn upcoming_events_due_together_prefer_the_expiration() {
    let transition = rule("move", "<Transition><Days>5</Days><StorageClass>COLD</StorageClass></Transition>");
    let expiration = rule("drop", "<Expiration><Days>5</Days></Expiration>");
    for rules in [format!("{transition}{expiration}"), format!("{expiration}{transition}")] {
        let event = upcoming(&lifecycle(&rules));
        assert_eq!((event.action, event.rule_id.as_str()), (DELETE_ACTION, "drop"), "{rules}");
    }
}
