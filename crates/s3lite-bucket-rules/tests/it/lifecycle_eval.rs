//! Lifecycle evaluation tables: expiry, transition, noncurrent versions, delete markers, restore and the
//! multi-version evaluator. `Lifecycle::eval` takes an explicit `now`, so every row is deterministic.
use crate::common::{at, s3_doc};
use s3lite_bucket_rules::internal::bucket::lifecycle::{
    Action, DELETE_ACTION, DELETE_ALL_VERSIONS_ACTION, DELETE_RESTORED_ACTION,
    DELETE_RESTORED_VERSION_ACTION, DELETE_VERSION_ACTION, DEL_MARKER_DELETE_ALL_VERSIONS_ACTION,
    Event, Lifecycle, NONE_ACTION, ObjectOpts, TRANSITION_ACTION, TRANSITION_COMPLETE,
    TRANSITION_VERSION_ACTION, expected_expiry_time, expiration, filter, new_evaluator,
    parse_lifecycle_config, zero_time,
};
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_time::Timestamp;

fn lifecycle(rules: &str) -> Lifecycle {
    let doc = s3_doc("LifecycleConfiguration", rules);
    let lc = parse_lifecycle_config(doc.as_bytes()).expect("parse");
    lc.ensure_valid(&lock::Retention::default()).expect("valid");
    lc
}

/// The latest version of `logs/a.txt`, written 2024-01-01 10:00 UTC.
fn latest() -> ObjectOpts {
    ObjectOpts {
        name: "logs/a.txt".into(),
        mod_time: at(2024, 1, 1, 10, 0),
        is_latest: true,
        version_id: "v1".into(),
        num_versions: 1,
        ..Default::default()
    }
}

/// A noncurrent version that was superseded on 2024-01-01 10:00 UTC.
fn noncurrent() -> ObjectOpts {
    ObjectOpts { is_latest: false, mod_time: at(2023, 12, 1, 0, 0), successor_mod_time: at(2024, 1, 1, 10, 0), ..latest() }
}

fn marker() -> ObjectOpts {
    ObjectOpts { delete_marker: true, ..latest() }
}

fn rule(id: &str, filter: &str, status: &str, actions: &str) -> String {
    format!("<Rule><ID>{id}</ID><Filter>{filter}</Filter><Status>{status}</Status>{actions}</Rule>")
}

fn expire_days(days: u32) -> String {
    rule("exp", "<Prefix>logs/</Prefix>", "Enabled", &format!("<Expiration><Days>{days}</Days></Expiration>"))
}

fn check(lc: &Lifecycle, object: &ObjectOpts, now: Timestamp, remaining: isize) -> Event {
    lc.eval(object, now, remaining)
}

#[test]
fn expiration_days_expire_at_the_midnight_after_modtime_plus_days() {
    let lc = lifecycle(&expire_days(30));
    // 2024-01-01 10:00 + 31 days truncated to midnight = 2024-02-01 00:00
    let rows = [
        (at(2024, 1, 31, 23, 59), NONE_ACTION),
        (at(2024, 2, 1, 0, 0), NONE_ACTION), // strictly after the expiry
        (at(2024, 2, 1, 0, 1), DELETE_ACTION),
    ];
    for (now, want) in rows {
        let event = check(&lc, &latest(), now, 0);
        assert_eq!(event.action, want, "now {now:?}");
    }
    let event = check(&lc, &latest(), at(2024, 3, 1, 0, 0), 0);
    assert_eq!((event.rule_id.as_str(), event.due), ("exp", at(2024, 2, 1, 0, 0)));
}

#[test]
fn an_expiration_date_fires_after_that_date_whatever_the_age() {
    let actions = "<Expiration><Date>2024-06-01T00:00:00Z</Date></Expiration>";
    let lc = lifecycle(&rule("d", "<Prefix></Prefix>", "Enabled", actions));
    assert_eq!(check(&lc, &latest(), at(2024, 5, 31, 0, 0), 0).action, NONE_ACTION);
    let event = check(&lc, &latest(), at(2024, 6, 2, 0, 0), 0);
    assert_eq!((event.action, event.due), (DELETE_ACTION, at(2024, 6, 1, 0, 0)));
}

#[test]
fn the_zero_now_asks_for_the_upcoming_event() {
    let lc = lifecycle(&expire_days(30));
    let event = check(&lc, &latest(), zero_time(), 0);
    assert_eq!((event.action, event.due), (DELETE_ACTION, at(2024, 2, 1, 0, 0)));
}

#[test]
fn filters_decide_whether_a_rule_applies() {
    let filter = "<And><Prefix>logs/</Prefix><Tag><Key>k</Key><Value>v</Value></Tag></And>";
    let tagged = rule("t", filter, "Enabled", "<Expiration><Days>1</Days></Expiration>");
    let now = at(2025, 1, 1, 0, 0);
    let lc = lifecycle(&tagged);
    let with_tag = ObjectOpts { user_tags: "k=v&x=y".into(), ..latest() };
    let other_tag = ObjectOpts { user_tags: "k=other".into(), ..latest() };
    let other_prefix = ObjectOpts { name: "data/a".into(), user_tags: "k=v".into(), ..latest() };
    assert_eq!(check(&lc, &with_tag, now, 0).action, DELETE_ACTION);
    assert_eq!(check(&lc, &other_tag, now, 0).action, NONE_ACTION);
    assert_eq!(check(&lc, &latest(), now, 0).action, NONE_ACTION, "no tags at all");
    assert_eq!(check(&lc, &other_prefix, now, 0).action, NONE_ACTION);
}

#[test]
fn a_disabled_rule_and_an_unnamed_object_never_fire() {
    let actions = "<Expiration><Days>1</Days></Expiration>";
    let disabled = lifecycle(&rule("x", "<Prefix></Prefix>", "Disabled", actions));
    let far = at(2030, 1, 1, 0, 0);
    assert_eq!(check(&disabled, &latest(), far, 0).action, NONE_ACTION);
    let lc = lifecycle(&expire_days(1));
    let unnamed = ObjectOpts { name: String::new(), ..latest() };
    assert_eq!(check(&lc, &unnamed, far, 0).action, NONE_ACTION);
    let zero_mod = ObjectOpts { mod_time: zero_time(), ..latest() };
    assert_eq!(check(&lc, &zero_mod, far, 0).action, NONE_ACTION);
}

#[test]
fn delete_all_versions_extension_replaces_the_plain_delete() {
    let actions = "<Expiration><Days>1</Days><ExpiredObjectAllVersions>true</ExpiredObjectAllVersions></Expiration>";
    let lc = lifecycle(&rule("all", "<Prefix>logs/</Prefix>", "Enabled", actions));
    assert_eq!(check(&lc, &latest(), at(2024, 2, 1, 0, 0), 0).action, DELETE_ALL_VERSIONS_ACTION);
}

#[test]
fn transition_days_pick_a_storage_class_and_stop_once_complete() {
    let actions = "<Transition><Days>10</Days><StorageClass>COLD</StorageClass></Transition>";
    let lc = lifecycle(&rule("tier", "<Prefix>logs/</Prefix>", "Enabled", actions));
    assert_eq!(check(&lc, &latest(), at(2024, 1, 11, 0, 0), 0).action, NONE_ACTION);
    let event = check(&lc, &latest(), at(2024, 1, 13, 0, 0), 0);
    assert_eq!((event.action, event.storage_class.as_str(), event.due), (TRANSITION_ACTION, "COLD", at(2024, 1, 12, 0, 0)));
    let done = ObjectOpts { transition_status: TRANSITION_COMPLETE.into(), ..latest() };
    assert_eq!(check(&lc, &done, at(2024, 3, 1, 0, 0), 0).action, NONE_ACTION);
}

#[test]
fn expiration_wins_over_a_transition_that_is_due_at_the_same_time() {
    let both = "<Expiration><Days>10</Days></Expiration>\
        <Transition><Days>10</Days><StorageClass>COLD</StorageClass></Transition>";
    let lc = lifecycle(&rule("both", "<Prefix>logs/</Prefix>", "Enabled", both));
    assert_eq!(check(&lc, &latest(), at(2024, 2, 1, 0, 0), 0).action, DELETE_ACTION);
}

#[test]
fn noncurrent_versions_expire_relative_to_their_successor() {
    let nve = "<NoncurrentVersionExpiration><NoncurrentDays>7</NoncurrentDays></NoncurrentVersionExpiration>";
    let lc = lifecycle(&rule("nc", "<Prefix>logs/</Prefix>", "Enabled", nve));
    // successor 2024-01-01 10:00 + 8 days truncated = 2024-01-09 00:00
    assert_eq!(check(&lc, &noncurrent(), at(2024, 1, 8, 12, 0), 0).action, NONE_ACTION);
    let event = check(&lc, &noncurrent(), at(2024, 1, 9, 0, 1), 0);
    assert_eq!((event.action, event.due), (DELETE_VERSION_ACTION, at(2024, 1, 9, 0, 0)));
    assert_eq!(check(&lc, &latest(), at(2024, 1, 9, 0, 1), 0).action, NONE_ACTION, "the latest version is untouched");
}

#[test]
fn noncurrent_transition_moves_old_versions_to_the_storage_class() {
    let nvt = "<NoncurrentVersionTransition><NoncurrentDays>3</NoncurrentDays><StorageClass>COLD</StorageClass>\
        </NoncurrentVersionTransition>";
    let lc = lifecycle(&rule("nct", "<Prefix>logs/</Prefix>", "Enabled", nvt));
    let event = check(&lc, &noncurrent(), at(2024, 1, 6, 0, 0), 0);
    assert_eq!((event.action, event.storage_class.as_str()), (TRANSITION_VERSION_ACTION, "COLD"));
    let as_marker = ObjectOpts { delete_marker: true, ..noncurrent() };
    assert_eq!(check(&lc, &as_marker, at(2024, 1, 6, 0, 0), 0).action, NONE_ACTION, "markers are not transitioned");
}

#[test]
fn a_lone_expired_delete_marker_is_removed_by_the_marker_rule() {
    let actions = "<Expiration><ExpiredObjectDeleteMarker>true</ExpiredObjectDeleteMarker></Expiration>";
    let lc = lifecycle(&rule("m", "<Prefix>logs/</Prefix>", "Enabled", actions));
    let event = check(&lc, &marker(), at(2024, 1, 2, 0, 0), 0);
    assert_eq!(event.action, DELETE_VERSION_ACTION);
    let two_versions = ObjectOpts { num_versions: 2, ..marker() };
    assert_eq!(check(&lc, &two_versions, at(2024, 1, 2, 0, 0), 0).action, NONE_ACTION, "not the only version");
}

#[test]
fn expiration_days_also_clean_up_old_lone_delete_markers() {
    let lc = lifecycle(&expire_days(5));
    assert_eq!(check(&lc, &marker(), at(2024, 1, 5, 0, 0), 0).action, NONE_ACTION);
    assert_eq!(check(&lc, &marker(), at(2024, 1, 8, 0, 0), 0).action, DELETE_VERSION_ACTION);
}

#[test]
fn delete_marker_expiration_removes_the_marker_with_all_versions() {
    let actions = "<DelMarkerExpiration><Days>2</Days></DelMarkerExpiration>";
    let lc = lifecycle(&rule("dm", "<Prefix>logs/</Prefix>", "Enabled", actions));
    let object_opts = ObjectOpts { num_versions: 3, ..marker() };
    assert_eq!(check(&lc, &object_opts, at(2024, 1, 2, 0, 0), 0).action, NONE_ACTION);
    let event = check(&lc, &object_opts, at(2024, 1, 5, 0, 0), 0);
    assert_eq!((event.action, event.rule_id.as_str()), (DEL_MARKER_DELETE_ALL_VERSIONS_ACTION, "dm"));
}

#[test]
fn a_restored_copy_is_deleted_after_its_restore_window() {
    let lc = lifecycle(&expire_days(3650));
    let restored = ObjectOpts { restore_expires: at(2024, 1, 10, 0, 0), ..latest() };
    assert_eq!(check(&lc, &restored, at(2024, 1, 9, 0, 0), 0).action, NONE_ACTION);
    assert_eq!(check(&lc, &restored, at(2024, 1, 11, 0, 0), 0).action, DELETE_RESTORED_ACTION);
    let old = ObjectOpts { is_latest: false, ..restored };
    assert_eq!(check(&lc, &old, at(2024, 1, 11, 0, 0), 0).action, DELETE_RESTORED_VERSION_ACTION);
}

#[test]
fn action_predicates_classify_every_action() {
    assert!(DELETE_ACTION.delete() && DELETE_VERSION_ACTION.delete() && DELETE_ALL_VERSIONS_ACTION.delete());
    assert!(DEL_MARKER_DELETE_ALL_VERSIONS_ACTION.delete() && !TRANSITION_ACTION.delete() && !NONE_ACTION.delete());
    assert!(DELETE_VERSION_ACTION.delete_versioned() && DELETE_RESTORED_VERSION_ACTION.delete_restored());
    assert!(DELETE_ALL_VERSIONS_ACTION.delete_all() && DEL_MARKER_DELETE_ALL_VERSIONS_ACTION.delete_all());
    assert!(!DELETE_ACTION.delete_all());
}

fn version(id: &str, mod_time: Timestamp, successor: Option<Timestamp>) -> ObjectOpts {
    let base = ObjectOpts { version_id: id.into(), mod_time: mod_time, num_versions: 3, ..latest() };
    match successor {
        Some(successor_time) => ObjectOpts { is_latest: false, successor_mod_time: successor_time, ..base },
        None => base,
    }
}

#[test]
fn the_evaluator_returns_one_event_per_version_with_the_noncurrent_budget() {
    let nve = "<NoncurrentVersionExpiration><NoncurrentDays>1</NoncurrentDays>\
        <NewerNoncurrentVersions>1</NewerNoncurrentVersions></NoncurrentVersionExpiration>";
    let lc = lifecycle(&rule("ev", "<Prefix>logs/</Prefix>", "Enabled", nve));
    let (t1, t2, t3) = (at(2024, 1, 1, 0, 0), at(2024, 2, 1, 0, 0), at(2024, 3, 1, 0, 0));
    let versions = [version("v3", t3, None), version("v2", t2, Some(t3)), version("v1", t1, Some(t2))];
    let events = new_evaluator(lc).eval(&versions, at(2025, 1, 1, 0, 0));
    let actions: Vec<Action> = events.iter().map(|event| event.action).collect();
    assert_eq!(actions, vec![NONE_ACTION, NONE_ACTION, DELETE_VERSION_ACTION], "one newer noncurrent version is kept");
}

#[test]
fn prediction_headers_report_the_expiry_date_and_rule() {
    let lc = lifecycle(&expire_days(30));
    let mut header_map = http::HeaderMap::new();
    lc.set_prediction_headers(&mut header_map, &latest());
    let expiration = header_map.get("x-amz-expiration").unwrap().to_str().unwrap();
    assert_eq!(expiration, r#"expiry-date="Thu, 01 Feb 2024 00:00:00 GMT", rule-id="exp""#);
}

#[test]
fn expected_expiry_time_is_a_midnight() {
    assert_eq!(expected_expiry_time(at(2020, 5, 21, 13, 42), 1), at(2020, 5, 23, 0, 0));
    assert_eq!(expected_expiry_time(at(2020, 5, 21, 13, 42), 0), at(2020, 5, 21, 13, 42), "zero days: unchanged");
}
