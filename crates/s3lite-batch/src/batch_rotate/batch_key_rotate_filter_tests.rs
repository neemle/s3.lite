//! Which versions a key rotation walk lists: its age, its dates, and the one of its tag, metadata or KMS filters.
#![warn(unused_must_use)]
use super::*;

fn seconds_ago(seconds: i64) -> Timestamp {
    Timestamp::from_secs_nanos(chrono::Utc::now().timestamp() - seconds, 0)
}

fn file(mod_time: Timestamp, metadata: &[(&str, &str)]) -> FileInfo {
    FileInfo { mod_time, metadata: metadata.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect(), ..Default::default() }
}

#[test]
fn a_version_outside_the_age_bounds_of_the_filter_is_not_rotated() {
    let older_than = BatchKeyRotateFilter { older_than: 3_600_000_000_000, ..Default::default() };
    assert!(older_than.selects(&file(seconds_ago(7_200), &[])), "older than the rule asks for");
    assert!(!older_than.selects(&file(seconds_ago(60), &[])), "too young for the rule");

    let newer_than = BatchKeyRotateFilter { newer_than: 3_600_000_000_000, ..Default::default() };
    assert!(newer_than.selects(&file(seconds_ago(60), &[])));
    assert!(!newer_than.selects(&file(seconds_ago(7_200), &[])), "older than the rule allows");
}

#[test]
fn a_version_outside_the_creation_dates_of_the_filter_is_not_rotated() {
    let after = BatchKeyRotateFilter { created_after: Timestamp::from_secs_nanos(1_600_000_000, 0), ..Default::default() };
    assert!(after.selects(&file(Timestamp::from_secs_nanos(1_700_000_000, 0), &[])), "created after the date of the rule");
    assert!(!after.selects(&file(Timestamp::from_secs_nanos(1_500_000_000, 0), &[])), "created before it");

    let before = BatchKeyRotateFilter { created_before: Timestamp::from_secs_nanos(1_600_000_000, 0), ..Default::default() };
    assert!(before.selects(&file(Timestamp::from_secs_nanos(1_500_000_000, 0), &[])));
    assert!(!before.selects(&file(Timestamp::from_secs_nanos(1_700_000_000, 0), &[])));
}

#[test]
fn the_tag_filter_of_a_rotation_is_matched_on_the_tags_the_version_was_written_with() {
    let rule = BatchKeyRotateFilter { tags: vec![BatchJobKV { key: "class".to_string(), value: "secret".to_string(), ..Default::default() }], ..Default::default() };
    assert!(rule.selects(&file(seconds_ago(60), &[("X-Amz-Tagging", "class=secret")])));
    assert!(!rule.selects(&file(seconds_ago(60), &[("X-Amz-Tagging", "class=open")])));
    assert!(!rule.selects(&file(seconds_ago(60), &[])), "a version without tags matches no tag filter");
    assert!(!rule.selects(&file(seconds_ago(60), &[("X-Amz-Tagging", "class=secret&=2")])));
}

#[test]
fn the_metadata_filter_is_the_one_that_runs_when_the_rule_has_no_tags() {
    let rule = BatchKeyRotateFilter { metadata: vec![BatchJobKV { key: "content-type".to_string(), value: "image/*".to_string(), ..Default::default() }], ..Default::default() };
    assert!(rule.selects(&file(seconds_ago(60), &[("content-type", "image/jpeg"), ("x-amz-meta-owner", "me")])));
    assert!(!rule.selects(&file(seconds_ago(60), &[("x-amz-storage-class", "image/jpeg")])), "a header that is neither x-amz-meta nor a standard one is not metadata");

    let both = BatchKeyRotateFilter {
        tags: vec![BatchJobKV { key: "class".to_string(), value: "secret".to_string(), ..Default::default() }],
        metadata: vec![BatchJobKV { key: "content-type".to_string(), value: "image/*".to_string(), ..Default::default() }],
        ..Default::default()
    };
    assert!(!both.selects(&file(seconds_ago(60), &[("content-type", "image/jpeg")])), "the tag filter is the one that decides when both are set");
}

#[test]
fn a_rule_that_names_user_metadata_is_answered_by_an_x_amz_meta_header() {
    let rule = BatchKeyRotateFilter { metadata: vec![BatchJobKV { key: "x-amz-meta-owner".to_string(), value: "me".to_string(), ..Default::default() }], ..Default::default() };

    assert!(rule.selects(&file(seconds_ago(60), &[("content-type", "text/plain"), ("x-amz-meta-owner", "me")])));
    assert!(!rule.selects(&file(seconds_ago(60), &[("content-type", "text/plain")])), "a standard header is not the user metadata the rule names");
}
