//! Lifecycle evaluation regression tests (DOS-83 blocker 1).
//!
//! The scanner emptied every bucket that had a lifecycle configuration: the ObjectOpts built from an
//! ObjectInfo carried the chrono default (unix epoch) as RestoreExpires, which the lifecycle package does not
//! treat as Go's zero time, so `Lifecycle::eval` emitted DeleteRestored(Version)Action for every version
//! whatever the rules said. These tests run the scanner's input path (FileInfo -> ObjectInfo ->
//! ToLifecycleOpts -> Evaluator) against fixed XML and objects.
use s3lite_time::Timestamp;
use chrono::Duration;
use s3lite_types::cmd::*;
use s3lite_api::internal::bucket::lifecycle::*;

fn parse(rules: &str) -> Lifecycle {
    let xml = format!(
        r#"<LifecycleConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/">{}</LifecycleConfiguration>"#,
        rules
    );
    let lc = ParseLifecycleConfig(std::io::Cursor::new(xml.as_bytes())).expect("parse lifecycle xml");
    lc.Validate(&Default::default()).expect("valid lifecycle config");
    lc
}

fn days_ago(d: i64) -> Timestamp {
    Timestamp::now() - Duration::days(d)
}

/// What getFileInfoVersions + FileInfo::ToObjectInfo hand to the scanner: versions newest first, the
/// latest one has no successor (an unset SuccessorModTime), every version knows the version count.
struct V {
    name: &'static str,
    id: &'static str,
    age_days: i64,
    delete_marker: bool,
    tags: &'static str,
}

fn versions(vs: &[V]) -> Vec<ObjectInfo> {
    let mut out: Vec<ObjectInfo> = Vec::new();
    for (i, v) in vs.iter().enumerate() {
        let mut fi = FileInfo {
            Volume: "bkt".into(),
            Name: v.name.into(),
            VersionID: v.id.into(),
            Deleted: v.delete_marker,
            IsLatest: i == 0,
            ModTime: days_ago(v.age_days),
            NumVersions: vs.len() as isize,
            Size: 3,
            ..Default::default()
        };
        if i > 0 {
            fi.SuccessorModTime = days_ago(vs[i - 1].age_days);
        }
        if v.tags != "" {
            fi.Metadata.insert("X-Amz-Tagging".into(), v.tags.into());
        }
        out.push(fi.ToObjectInfo(&s3lite_types::cmd::NoDecrypter, "bkt", v.name, true));
    }
    out
}

fn eval(lc: &Lifecycle, objs: &[ObjectInfo]) -> Vec<Action> {
    let opts: Vec<ObjectOpts> = objs.iter().map(s3lite_types::cmd::ObjectInfo::ToLifecycleOpts).collect();
    NewEvaluator(lc.clone()).Eval(&opts).expect("eval").iter().map(|e| e.Action).collect()
}

fn single(name: &'static str, age: i64) -> Vec<ObjectInfo> {
    versions(&[V { name, id: "v1", age_days: age, delete_marker: false, tags: "" }])
}

const PREFIX_DAYS: &str = r#"<Rule><ID>a</ID><Filter><Prefix>logs/</Prefix></Filter><Status>Enabled</Status><Expiration><Days>365</Days></Expiration><NoncurrentVersionExpiration><NoncurrentDays>30</NoncurrentDays></NoncurrentVersionExpiration></Rule>"#;

#[test]
fn unset_times_reach_the_lifecycle_package_as_go_zero() {
    let o = single("other", 1)[0].ToLifecycleOpts();
    assert!(isZeroTime(&o.RestoreExpires), "RestoreExpires {:?}", o.RestoreExpires);
    assert!(isZeroTime(&o.SuccessorModTime), "SuccessorModTime {:?}", o.SuccessorModTime);
    // noncurrent: the successor is a real time and must be kept
    let vs = versions(&[
        V { name: "k", id: "v2", age_days: 1, delete_marker: false, tags: "" },
        V { name: "k", id: "v1", age_days: 50, delete_marker: false, tags: "" },
    ]);
    let o = vs[1].ToLifecycleOpts();
    assert!(!isZeroTime(&o.SuccessorModTime));
    assert!(isZeroTime(&o.RestoreExpires));
}

#[test]
fn no_rule_applies_nothing_happens() {
    // The shape of the data-loss: fresh objects inside and outside the prefix, with and without noncurrent versions.
    let lc = parse(PREFIX_DAYS);
    assert_eq!(eval(&lc, &single("other", 1)), vec![NoneAction]);
    assert_eq!(eval(&lc, &single("logs/a", 1)), vec![NoneAction]);
    let vs = versions(&[
        V { name: "other", id: "v2", age_days: 1, delete_marker: false, tags: "" },
        V { name: "other", id: "v1", age_days: 2, delete_marker: false, tags: "" },
    ]);
    assert_eq!(eval(&lc, &vs), vec![NoneAction, NoneAction]);
    // noncurrent version outside the prefix is old, but the rule is for logs/
    let vs = versions(&[
        V { name: "other", id: "v2", age_days: 100, delete_marker: false, tags: "" },
        V { name: "other", id: "v1", age_days: 200, delete_marker: false, tags: "" },
    ]);
    assert_eq!(eval(&lc, &vs), vec![NoneAction, NoneAction]);
}

#[test]
fn prefix_filter() {
    let lc = parse(PREFIX_DAYS);
    // old enough, inside the prefix: expires; outside: untouched
    assert_eq!(eval(&lc, &single("logs/a", 400)), vec![DeleteAction]);
    assert_eq!(eval(&lc, &single("other", 400)), vec![NoneAction]);
    // deprecated Rule/Prefix works the same
    let lc = parse(r#"<Rule><ID>a</ID><Prefix>logs/</Prefix><Status>Enabled</Status><Expiration><Days>1</Days></Expiration></Rule>"#);
    assert_eq!(eval(&lc, &single("logs/a", 5)), vec![DeleteAction]);
    assert_eq!(eval(&lc, &single("x/a", 5)), vec![NoneAction]);
}

#[test]
fn days_not_yet_reached() {
    let lc = parse(PREFIX_DAYS);
    assert_eq!(eval(&lc, &single("logs/a", 364)), vec![NoneAction]);
    assert_eq!(eval(&lc, &single("logs/a", 0)), vec![NoneAction]);
    // a far future Date never matches
    let lc = parse(r#"<Rule><ID>d</ID><Status>Enabled</Status><Filter><Prefix></Prefix></Filter><Expiration><Date>2999-01-01T00:00:00Z</Date></Expiration></Rule>"#);
    assert_eq!(eval(&lc, &single("a", 4000)), vec![NoneAction]);
    // a Date in the past does
    let lc = parse(r#"<Rule><ID>d</ID><Status>Enabled</Status><Filter><Prefix></Prefix></Filter><Expiration><Date>2001-01-01T00:00:00Z</Date></Expiration></Rule>"#);
    assert_eq!(eval(&lc, &single("a", 4)), vec![DeleteAction]);
}

#[test]
fn disabled_rule() {
    let lc = parse(r#"<Rule><ID>c</ID><Status>Disabled</Status><Filter><Prefix></Prefix></Filter><Expiration><Days>1</Days></Expiration><NoncurrentVersionExpiration><NoncurrentDays>1</NoncurrentDays></NoncurrentVersionExpiration></Rule>"#);
    assert_eq!(eval(&lc, &single("a", 100)), vec![NoneAction]);
    let vs = versions(&[
        V { name: "a", id: "v2", age_days: 50, delete_marker: false, tags: "" },
        V { name: "a", id: "v1", age_days: 90, delete_marker: false, tags: "" },
    ]);
    assert_eq!(eval(&lc, &vs), vec![NoneAction, NoneAction]);
}

#[test]
fn noncurrent_days() {
    let lc = parse(PREFIX_DAYS);
    // v1 became noncurrent 50 days ago (successor v2 is 50 days old): expires; v2 is current: stays
    let vs = versions(&[
        V { name: "logs/a", id: "v2", age_days: 50, delete_marker: false, tags: "" },
        V { name: "logs/a", id: "v1", age_days: 90, delete_marker: false, tags: "" },
    ]);
    assert_eq!(eval(&lc, &vs), vec![NoneAction, DeleteVersionAction]);
    // became noncurrent 5 days ago: stays, however old the version itself is
    let vs = versions(&[
        V { name: "logs/a", id: "v2", age_days: 5, delete_marker: false, tags: "" },
        V { name: "logs/a", id: "v1", age_days: 900, delete_marker: false, tags: "" },
    ]);
    assert_eq!(eval(&lc, &vs), vec![NoneAction, NoneAction]);
}

#[test]
fn newer_noncurrent_versions_are_retained() {
    let lc = parse(r#"<Rule><ID>n</ID><Status>Enabled</Status><Filter><Prefix></Prefix></Filter><NoncurrentVersionExpiration><NoncurrentDays>1</NoncurrentDays><NewerNoncurrentVersions>2</NewerNoncurrentVersions></NoncurrentVersionExpiration></Rule>"#);
    let vs = versions(&[
        V { name: "a", id: "v4", age_days: 10, delete_marker: false, tags: "" },
        V { name: "a", id: "v3", age_days: 20, delete_marker: false, tags: "" },
        V { name: "a", id: "v2", age_days: 30, delete_marker: false, tags: "" },
        V { name: "a", id: "v1", age_days: 40, delete_marker: false, tags: "" },
    ]);
    // v3 and v2 are the two newest noncurrent versions: kept; v1 goes
    assert_eq!(eval(&lc, &vs), vec![NoneAction, NoneAction, NoneAction, DeleteVersionAction]);
}

#[test]
fn expired_object_delete_marker() {
    let lc = parse(r#"<Rule><ID>dm</ID><Status>Enabled</Status><Filter><Prefix>d/</Prefix></Filter><Expiration><ExpiredObjectDeleteMarker>true</ExpiredObjectDeleteMarker></Expiration></Rule>"#);
    // a lone delete marker under the prefix goes
    let lone = versions(&[V { name: "d/x", id: "m1", age_days: 1, delete_marker: true, tags: "" }]);
    assert_eq!(eval(&lc, &lone), vec![DeleteVersionAction]);
    // outside the prefix it stays
    let lone = versions(&[V { name: "o/x", id: "m1", age_days: 1, delete_marker: true, tags: "" }]);
    assert_eq!(eval(&lc, &lone), vec![NoneAction]);
    // a delete marker that still hides a version stays, and so does the version
    let both = versions(&[
        V { name: "d/x", id: "m1", age_days: 1, delete_marker: true, tags: "" },
        V { name: "d/x", id: "v1", age_days: 20, delete_marker: false, tags: "" },
    ]);
    assert_eq!(eval(&lc, &both), vec![NoneAction, NoneAction]);
    // plain objects are not touched by this rule
    assert_eq!(eval(&lc, &single("d/y", 500)), vec![NoneAction]);
}

#[test]
fn tag_filter() {
    let lc = parse(r#"<Rule><ID>t</ID><Status>Enabled</Status><Filter><Tag><Key>k</Key><Value>v</Value></Tag></Filter><Expiration><Days>1</Days></Expiration></Rule>"#);
    let tagged = versions(&[V { name: "a", id: "v1", age_days: 10, delete_marker: false, tags: "k=v" }]);
    let other_tag = versions(&[V { name: "a", id: "v1", age_days: 10, delete_marker: false, tags: "k=x" }]);
    let untagged = single("a", 10);
    assert_eq!(eval(&lc, &tagged), vec![DeleteAction]);
    assert_eq!(eval(&lc, &other_tag), vec![NoneAction]);
    assert_eq!(eval(&lc, &untagged), vec![NoneAction]);
    // the And form needs the prefix as well
    let lc = parse(r#"<Rule><ID>t</ID><Status>Enabled</Status><Filter><And><Prefix>p/</Prefix><Tag><Key>k</Key><Value>v</Value></Tag></And></Filter><Expiration><Days>1</Days></Expiration></Rule>"#);
    let tagged_in = versions(&[V { name: "p/a", id: "v1", age_days: 10, delete_marker: false, tags: "k=v" }]);
    let tagged_out = versions(&[V { name: "q/a", id: "v1", age_days: 10, delete_marker: false, tags: "k=v" }]);
    assert_eq!(eval(&lc, &tagged_in), vec![DeleteAction]);
    assert_eq!(eval(&lc, &tagged_out), vec![NoneAction]);
}

#[test]
fn restored_object_expiry_only_when_restore_expires_is_set_and_past() {
    let lc = parse(PREFIX_DAYS);
    let mut o = single("other", 1).remove(0);
    o.RestoreExpires = Timestamp::now() - Duration::hours(1);
    assert_eq!(eval(&lc, &[o.clone()]), vec![DeleteRestoredAction]);
    o.RestoreExpires = Timestamp::now() + Duration::hours(1);
    assert_eq!(eval(&lc, &[o]), vec![NoneAction]);
}

#[test]
fn prediction_headers_of_the_latest_version() {
    // x-amz-expiration for a latest version is its Expiration.Days date, not a noncurrent expiry
    let lc = parse(PREFIX_DAYS);
    let o = single("logs/a", 10).remove(0);
    let ev = lc.eval(&o.ToLifecycleOpts(), zeroTime(), 0);
    assert_eq!(ev.Action, DeleteAction);
    let want = ExpectedExpiryTime(o.ModTime, 365);
    assert_eq!(ev.Due, want);
    // outside the prefix: no header at all
    let o = single("other", 10).remove(0);
    assert_eq!(lc.eval(&o.ToLifecycleOpts(), zeroTime(), 0).Action, NoneAction);
}
