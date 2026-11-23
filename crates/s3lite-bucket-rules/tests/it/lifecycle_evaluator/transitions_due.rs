use crate::common::*;
use s3lite_bucket_rules::internal::bucket::lifecycle::*;
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_bucket_rules::internal::bucket::object::lock::{
    AMZ_OBJECT_LOCK_LEGAL_HOLD, AMZ_OBJECT_LOCK_MODE, AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE,
};
use s3lite_bucket_rules::internal::bucket::replication;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use crate::lifecycle_evaluator::versions_locked::{latest, lifecycle, noncurrent, rule, upcoming};
use crate::lifecycle_evaluator::constants::NOW;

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
