//! Lifecycle evaluation tables: expiry, transition, noncurrent versions, delete markers, restore and the
//! multi-version evaluator. `Lifecycle::eval` takes an explicit `now`, so every row is deterministic.
use super::common::*;
use s3lite_bucket_rules::internal::bucket::lifecycle::*;
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_gostd::vendor::net_http::{Header, ResponseWriter};
use s3lite_kernel::domain::kernel::gotime::Time;

fn lifecycle(rules: &str) -> Lifecycle {
    let doc = s3_doc("LifecycleConfiguration", rules);
    let lc = ParseLifecycleConfig(doc.as_bytes()).expect("parse");
    lc.Validate(&lock::Retention::default()).expect("valid");
    lc
}

/// The latest version of `logs/a.txt`, written 2024-01-01 10:00 UTC.
fn latest() -> ObjectOpts {
    ObjectOpts {
        Name: "logs/a.txt".into(),
        ModTime: at(2024, 1, 1, 10, 0),
        IsLatest: true,
        VersionID: "v1".into(),
        NumVersions: 1,
        ..Default::default()
    }
}

/// A noncurrent version that was superseded on 2024-01-01 10:00 UTC.
fn noncurrent() -> ObjectOpts {
    ObjectOpts { IsLatest: false, ModTime: at(2023, 12, 1, 0, 0), SuccessorModTime: at(2024, 1, 1, 10, 0), ..latest() }
}

fn marker() -> ObjectOpts {
    ObjectOpts { DeleteMarker: true, ..latest() }
}

fn rule(id: &str, filter: &str, status: &str, actions: &str) -> String {
    format!("<Rule><ID>{id}</ID><Filter>{filter}</Filter><Status>{status}</Status>{actions}</Rule>")
}

fn expire_days(days: u32) -> String {
    rule("exp", "<Prefix>logs/</Prefix>", "Enabled", &format!("<Expiration><Days>{days}</Days></Expiration>"))
}

fn check(lc: &Lifecycle, obj: &ObjectOpts, now: Time, remaining: isize) -> Event {
    lc.eval(obj, now, remaining)
}

#[test]
fn expiration_days_expire_at_the_midnight_after_modtime_plus_days() {
    let lc = lifecycle(&expire_days(30));
    // 2024-01-01 10:00 + 31 days truncated to midnight = 2024-02-01 00:00
    let rows = [
        (at(2024, 1, 31, 23, 59), NoneAction),
        (at(2024, 2, 1, 0, 0), NoneAction), // strictly after the expiry
        (at(2024, 2, 1, 0, 1), DeleteAction),
    ];
    for (now, want) in rows {
        let e = check(&lc, &latest(), now, 0);
        assert_eq!(e.Action, want, "now {now:?}");
    }
    let e = check(&lc, &latest(), at(2024, 3, 1, 0, 0), 0);
    assert_eq!((e.RuleID.as_str(), e.Due), ("exp", at(2024, 2, 1, 0, 0)));
}

#[test]
fn an_expiration_date_fires_after_that_date_whatever_the_age() {
    let actions = "<Expiration><Date>2024-06-01T00:00:00Z</Date></Expiration>";
    let lc = lifecycle(&rule("d", "<Prefix></Prefix>", "Enabled", actions));
    assert_eq!(check(&lc, &latest(), at(2024, 5, 31, 0, 0), 0).Action, NoneAction);
    let e = check(&lc, &latest(), at(2024, 6, 2, 0, 0), 0);
    assert_eq!((e.Action, e.Due), (DeleteAction, at(2024, 6, 1, 0, 0)));
}

#[test]
fn the_zero_now_asks_for_the_upcoming_event() {
    let lc = lifecycle(&expire_days(30));
    let e = check(&lc, &latest(), zeroTime(), 0);
    assert_eq!((e.Action, e.Due), (DeleteAction, at(2024, 2, 1, 0, 0)));
}

#[test]
fn filters_decide_whether_a_rule_applies() {
    let filter = "<And><Prefix>logs/</Prefix><Tag><Key>k</Key><Value>v</Value></Tag></And>";
    let tagged = rule("t", filter, "Enabled", "<Expiration><Days>1</Days></Expiration>");
    let now = at(2025, 1, 1, 0, 0);
    let lc = lifecycle(&tagged);
    let with_tag = ObjectOpts { UserTags: "k=v&x=y".into(), ..latest() };
    let other_tag = ObjectOpts { UserTags: "k=other".into(), ..latest() };
    let other_prefix = ObjectOpts { Name: "data/a".into(), UserTags: "k=v".into(), ..latest() };
    assert_eq!(check(&lc, &with_tag, now, 0).Action, DeleteAction);
    assert_eq!(check(&lc, &other_tag, now, 0).Action, NoneAction);
    assert_eq!(check(&lc, &latest(), now, 0).Action, NoneAction, "no tags at all");
    assert_eq!(check(&lc, &other_prefix, now, 0).Action, NoneAction);
}

#[test]
fn a_disabled_rule_and_an_unnamed_object_never_fire() {
    let actions = "<Expiration><Days>1</Days></Expiration>";
    let disabled = lifecycle(&rule("x", "<Prefix></Prefix>", "Disabled", actions));
    let far = at(2030, 1, 1, 0, 0);
    assert_eq!(check(&disabled, &latest(), far, 0).Action, NoneAction);
    let lc = lifecycle(&expire_days(1));
    let unnamed = ObjectOpts { Name: String::new(), ..latest() };
    assert_eq!(check(&lc, &unnamed, far, 0).Action, NoneAction);
    let zero_mod = ObjectOpts { ModTime: zeroTime(), ..latest() };
    assert_eq!(check(&lc, &zero_mod, far, 0).Action, NoneAction);
}

#[test]
fn delete_all_versions_extension_replaces_the_plain_delete() {
    let actions = "<Expiration><Days>1</Days><ExpiredObjectAllVersions>true</ExpiredObjectAllVersions></Expiration>";
    let lc = lifecycle(&rule("all", "<Prefix>logs/</Prefix>", "Enabled", actions));
    assert_eq!(check(&lc, &latest(), at(2024, 2, 1, 0, 0), 0).Action, DeleteAllVersionsAction);
}

#[test]
fn transition_days_pick_a_storage_class_and_stop_once_complete() {
    let actions = "<Transition><Days>10</Days><StorageClass>COLD</StorageClass></Transition>";
    let lc = lifecycle(&rule("tier", "<Prefix>logs/</Prefix>", "Enabled", actions));
    assert_eq!(check(&lc, &latest(), at(2024, 1, 11, 0, 0), 0).Action, NoneAction);
    let e = check(&lc, &latest(), at(2024, 1, 13, 0, 0), 0);
    assert_eq!((e.Action, e.StorageClass.as_str(), e.Due), (TransitionAction, "COLD", at(2024, 1, 12, 0, 0)));
    let done = ObjectOpts { TransitionStatus: TransitionComplete.into(), ..latest() };
    assert_eq!(check(&lc, &done, at(2024, 3, 1, 0, 0), 0).Action, NoneAction);
}

#[test]
fn expiration_wins_over_a_transition_that_is_due_at_the_same_time() {
    let both = "<Expiration><Days>10</Days></Expiration>\
        <Transition><Days>10</Days><StorageClass>COLD</StorageClass></Transition>";
    let lc = lifecycle(&rule("both", "<Prefix>logs/</Prefix>", "Enabled", both));
    assert_eq!(check(&lc, &latest(), at(2024, 2, 1, 0, 0), 0).Action, DeleteAction);
}

#[test]
fn noncurrent_versions_expire_relative_to_their_successor() {
    let nve = "<NoncurrentVersionExpiration><NoncurrentDays>7</NoncurrentDays></NoncurrentVersionExpiration>";
    let lc = lifecycle(&rule("nc", "<Prefix>logs/</Prefix>", "Enabled", nve));
    // successor 2024-01-01 10:00 + 8 days truncated = 2024-01-09 00:00
    assert_eq!(check(&lc, &noncurrent(), at(2024, 1, 8, 12, 0), 0).Action, NoneAction);
    let e = check(&lc, &noncurrent(), at(2024, 1, 9, 0, 1), 0);
    assert_eq!((e.Action, e.Due), (DeleteVersionAction, at(2024, 1, 9, 0, 0)));
    assert_eq!(check(&lc, &latest(), at(2024, 1, 9, 0, 1), 0).Action, NoneAction, "the latest version is untouched");
}

#[test]
fn newer_noncurrent_versions_keeps_the_requested_number_of_versions() {
    let nve = "<NoncurrentVersionExpiration><NoncurrentDays>1</NoncurrentDays>\
        <NewerNoncurrentVersions>2</NewerNoncurrentVersions></NoncurrentVersionExpiration>";
    let lc = lifecycle(&rule("keep", "<Prefix>logs/</Prefix>", "Enabled", nve));
    let now = at(2025, 1, 1, 0, 0);
    assert_eq!(check(&lc, &noncurrent(), now, 1).Action, NoneAction, "only one newer noncurrent version remains");
    assert_eq!(check(&lc, &noncurrent(), now, 2).Action, DeleteVersionAction);
    let limit = lc.NoncurrentVersionsExpirationLimit(&noncurrent());
    assert_eq!((limit.RuleID.as_str(), limit.NewerNoncurrentVersions, limit.NoncurrentDays), ("keep", 2, 1));
}

#[test]
fn noncurrent_transition_moves_old_versions_to_the_storage_class() {
    let nvt = "<NoncurrentVersionTransition><NoncurrentDays>3</NoncurrentDays><StorageClass>COLD</StorageClass>\
        </NoncurrentVersionTransition>";
    let lc = lifecycle(&rule("nct", "<Prefix>logs/</Prefix>", "Enabled", nvt));
    let e = check(&lc, &noncurrent(), at(2024, 1, 6, 0, 0), 0);
    assert_eq!((e.Action, e.StorageClass.as_str()), (TransitionVersionAction, "COLD"));
    let as_marker = ObjectOpts { DeleteMarker: true, ..noncurrent() };
    assert_eq!(check(&lc, &as_marker, at(2024, 1, 6, 0, 0), 0).Action, NoneAction, "markers are not transitioned");
}

#[test]
fn a_lone_expired_delete_marker_is_removed_by_the_marker_rule() {
    let actions = "<Expiration><ExpiredObjectDeleteMarker>true</ExpiredObjectDeleteMarker></Expiration>";
    let lc = lifecycle(&rule("m", "<Prefix>logs/</Prefix>", "Enabled", actions));
    let e = check(&lc, &marker(), at(2024, 1, 2, 0, 0), 0);
    assert_eq!(e.Action, DeleteVersionAction);
    let two_versions = ObjectOpts { NumVersions: 2, ..marker() };
    assert_eq!(check(&lc, &two_versions, at(2024, 1, 2, 0, 0), 0).Action, NoneAction, "not the only version");
}

#[test]
fn expiration_days_also_clean_up_old_lone_delete_markers() {
    let lc = lifecycle(&expire_days(5));
    assert_eq!(check(&lc, &marker(), at(2024, 1, 5, 0, 0), 0).Action, NoneAction);
    assert_eq!(check(&lc, &marker(), at(2024, 1, 8, 0, 0), 0).Action, DeleteVersionAction);
}

#[test]
fn delete_marker_expiration_removes_the_marker_with_all_versions() {
    let actions = "<DelMarkerExpiration><Days>2</Days></DelMarkerExpiration>";
    let lc = lifecycle(&rule("dm", "<Prefix>logs/</Prefix>", "Enabled", actions));
    let m = ObjectOpts { NumVersions: 3, ..marker() };
    assert_eq!(check(&lc, &m, at(2024, 1, 2, 0, 0), 0).Action, NoneAction);
    let e = check(&lc, &m, at(2024, 1, 5, 0, 0), 0);
    assert_eq!((e.Action, e.RuleID.as_str()), (DelMarkerDeleteAllVersionsAction, "dm"));
}

#[test]
fn a_restored_copy_is_deleted_after_its_restore_window() {
    let lc = lifecycle(&expire_days(3650));
    let restored = ObjectOpts { RestoreExpires: at(2024, 1, 10, 0, 0), ..latest() };
    assert_eq!(check(&lc, &restored, at(2024, 1, 9, 0, 0), 0).Action, NoneAction);
    assert_eq!(check(&lc, &restored, at(2024, 1, 11, 0, 0), 0).Action, DeleteRestoredAction);
    let old = ObjectOpts { IsLatest: false, ..restored };
    assert_eq!(check(&lc, &old, at(2024, 1, 11, 0, 0), 0).Action, DeleteRestoredVersionAction);
}

#[test]
fn action_predicates_classify_every_action() {
    assert!(DeleteAction.Delete() && DeleteVersionAction.Delete() && DeleteAllVersionsAction.Delete());
    assert!(DelMarkerDeleteAllVersionsAction.Delete() && !TransitionAction.Delete() && !NoneAction.Delete());
    assert!(DeleteVersionAction.DeleteVersioned() && DeleteRestoredVersionAction.DeleteRestored());
    assert!(DeleteAllVersionsAction.DeleteAll() && DelMarkerDeleteAllVersionsAction.DeleteAll());
    assert!(!DeleteAction.DeleteAll());
}

fn version(id: &str, mod_time: Time, successor: Option<Time>) -> ObjectOpts {
    let base = ObjectOpts { VersionID: id.into(), ModTime: mod_time, NumVersions: 3, ..latest() };
    match successor {
        Some(s) => ObjectOpts { IsLatest: false, SuccessorModTime: s, ..base },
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
    let events = NewEvaluator(lc).eval(&versions, at(2025, 1, 1, 0, 0));
    let actions: Vec<Action> = events.iter().map(|e| e.Action).collect();
    assert_eq!(actions, vec![NoneAction, NoneAction, DeleteVersionAction], "one newer noncurrent version is kept");
}

#[derive(Default)]
struct RecordingWriter {
    h: Header,
}

impl ResponseWriter for RecordingWriter {
    fn Header(&mut self) -> &mut Header {
        &mut self.h
    }
    fn Write(&mut self, b: &[u8]) -> anyhow::Result<usize> {
        Ok(b.len())
    }
    fn WriteHeader(&mut self, _status: i32) {}
}

#[test]
fn prediction_headers_report_the_expiry_date_and_rule() {
    let lc = lifecycle(&expire_days(30));
    let mut w = RecordingWriter::default();
    lc.SetPredictionHeaders(&mut w, &latest());
    let v = w.h.Get("x-amz-expiration");
    assert_eq!(v, r#"expiry-date="Thu, 01 Feb 2024 00:00:00 GMT", rule-id="exp""#);
}

#[test]
fn expected_expiry_time_is_a_midnight() {
    assert_eq!(ExpectedExpiryTime(at(2020, 5, 21, 13, 42), 1), at(2020, 5, 23, 0, 0));
    assert_eq!(ExpectedExpiryTime(at(2020, 5, 21, 13, 42), 0), at(2020, 5, 21, 13, 42), "zero days: unchanged");
}
