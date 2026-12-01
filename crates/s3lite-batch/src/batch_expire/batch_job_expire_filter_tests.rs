//! Which versions of a key a rule of an expire job matches, and what makes a rule invalid.
#![warn(unused_must_use)]
use super::*;
use std::collections::HashMap;

fn headers(entries: &[(&str, &str)]) -> HashMap<String, String> {
    entries.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
}

#[test]
fn a_rule_expires_only_the_kind_of_version_it_was_written_for() {
    let now = Timestamp::now();
    let version = ObjectInfo { name: "a.jpg".to_string(), ..Default::default() };
    let marker = ObjectInfo { name: "a.jpg".to_string(), delete_marker: true, ..Default::default() };
    let object_rule = BatchJobExpireFilter { type_: BATCH_JOB_EXPIRE_OBJECT.to_string(), ..Default::default() };
    let deleted_rule = BatchJobExpireFilter { type_: BATCH_JOB_EXPIRE_DELETED.to_string(), ..Default::default() };

    assert!(object_rule.matches(&version, now));
    assert!(!object_rule.matches(&marker, now));
    assert!(deleted_rule.matches(&marker, now));
    assert!(!deleted_rule.matches(&version, now));

    let unknown = BatchJobExpireFilter { type_: "everything".to_string(), ..Default::default() };
    assert!(!unknown.matches(&version, now), "a type the validation of a job never accepts matches nothing");
}

#[test]
fn the_name_and_the_age_of_a_version_put_it_in_or_out_of_the_rule() {
    let now = Timestamp::now();
    let rule = BatchJobExpireFilter {
        type_: BATCH_JOB_EXPIRE_OBJECT.to_string(),
        name: "photo*".to_string(),
        older_than: xtime::Duration(Duration::from_secs(3_600)),
        ..Default::default()
    };
    let aged = |mod_time: Timestamp| ObjectInfo { name: "photo1.jpg".to_string(), mod_time, ..Default::default() };

    assert!(rule.matches(&aged(Timestamp::from_secs_nanos(1_500_000_000, 0)), now), "named and older than the rule asks for");
    assert!(!rule.matches(&ObjectInfo { name: "other.jpg".to_string(), mod_time: Timestamp::from_secs_nanos(1_500_000_000, 0), ..Default::default() }, now), "the name of the rule is a wildcard over the key");
    assert!(!rule.matches(&aged(now), now), "a version written now is not older than an hour");
    assert!(rule.matches(&aged(Timestamp::from_secs_nanos(1_500_000_000, 0)), now));

    let dated = BatchJobExpireFilter { type_: BATCH_JOB_EXPIRE_OBJECT.to_string(), created_before: Some(Timestamp::from_secs_nanos(2_000_000_000, 0)), ..Default::default() };
    assert!(dated.matches(&aged(Timestamp::from_secs_nanos(1_900_000_000, 0)), now), "created before the date of the rule");
    assert!(!dated.matches(&aged(Timestamp::from_secs_nanos(2_100_000_000, 0)), now), "created after it");
}

#[test]
fn the_tags_of_a_rule_are_matched_on_a_version_and_never_on_a_marker() {
    let now = Timestamp::now();
    let tags = vec![BatchJobKV { key: "name".to_string(), value: "pick*".to_string(), ..Default::default() }];
    let rule = BatchJobExpireFilter { type_: BATCH_JOB_EXPIRE_OBJECT.to_string(), tags: tags.clone(), ..Default::default() };

    assert!(rule.matches(&ObjectInfo { name: "a.jpg".to_string(), user_tags: "name=pick1".to_string(), ..Default::default() }, now));
    assert!(!rule.matches(&ObjectInfo { name: "a.jpg".to_string(), user_tags: "name=drop1".to_string(), ..Default::default() }, now), "the value of the tag is a wildcard too");
    assert!(!rule.matches(&ObjectInfo { name: "a.jpg".to_string(), user_tags: "name=pick1&=2".to_string(), ..Default::default() }, now), "a tag string that does not parse matches nothing");

    let deleted_rule = BatchJobExpireFilter { type_: BATCH_JOB_EXPIRE_DELETED.to_string(), tags, ..Default::default() };
    assert!(deleted_rule.matches(&ObjectInfo { name: "a.jpg".to_string(), delete_marker: true, ..Default::default() }, now), "a delete marker carries no tags and is not checked for them");
}

#[test]
fn the_metadata_of_a_rule_is_matched_on_the_user_and_standard_headers_only() {
    let now = Timestamp::now();
    let rule = BatchJobExpireFilter { type_: BATCH_JOB_EXPIRE_OBJECT.to_string(), metadata: vec![BatchJobKV { key: "content-type".to_string(), value: "image/*".to_string(), ..Default::default() }], ..Default::default() };

    let stored = ObjectInfo { name: "a.jpg".to_string(), user_defined: headers(&[("content-type", "image/jpeg"), ("x-amz-storage-class", "STANDARD")]), ..Default::default() };
    assert!(rule.matches(&stored, now));

    let other = ObjectInfo { name: "a.jpg".to_string(), user_defined: headers(&[("x-amz-storage-class", "image/jpeg")]), ..Default::default() };
    assert!(!rule.matches(&other, now), "a header that is neither x-amz-meta nor a standard one is not metadata of the version");
}

#[test]
fn the_size_of_a_version_is_matched_by_the_bounds_of_the_rule() {
    let rule: BatchJobExpireFilter = serde_json::from_str(r#"{"type":"object","size":{"lessThan":10485760,"greaterThan":1048576}}"#).unwrap();
    let now = Timestamp::now();
    let sized = |size: i64| ObjectInfo { name: "a.jpg".to_string(), size, ..Default::default() };

    assert!(rule.matches(&sized(5_000_000), now));
    assert!(!rule.matches(&sized(1_000), now), "smaller than the rule allows");
    assert!(!rule.matches(&sized(20_000_000), now), "bigger than the rule allows");
}

#[test]
fn a_rule_is_valid_when_its_type_its_keys_its_dates_and_its_bounds_are() {
    let good = BatchJobExpireFilter {
        type_: BATCH_JOB_EXPIRE_OBJECT.to_string(),
        tags: vec![BatchJobKV { key: "name".to_string(), value: "pick*".to_string(), ..Default::default() }],
        purge: BatchJobExpirePurge { retain_versions: 5, ..Default::default() },
        created_before: Some(Timestamp::from_secs_nanos(1_500_000_000, 0)),
        ..Default::default()
    };
    assert!(good.ensure_valid().is_ok());

    let deleted = BatchJobExpireFilter { type_: BATCH_JOB_EXPIRE_DELETED.to_string(), ..Default::default() };
    assert!(deleted.ensure_valid().is_ok());
    let deleted_with_tags = BatchJobExpireFilter { type_: BATCH_JOB_EXPIRE_DELETED.to_string(), tags: good.tags.clone(), ..Default::default() };
    assert!(deleted_with_tags.ensure_valid().unwrap_err().to_string().contains("delete type filter can't have tags or metadata"));

    let unknown = BatchJobExpireFilter { type_: "everything".to_string(), ..Default::default() };
    assert!(unknown.ensure_valid().unwrap_err().to_string().contains("invalid batch-expire type"));

    let empty_key = BatchJobExpireFilter { type_: BATCH_JOB_EXPIRE_OBJECT.to_string(), tags: vec![BatchJobKV { value: "pick*".to_string(), ..Default::default() }], ..Default::default() };
    assert!(empty_key.ensure_valid().unwrap_err().to_string().contains("key can't be empty"));

    let negative_retain = BatchJobExpireFilter { type_: BATCH_JOB_EXPIRE_OBJECT.to_string(), purge: BatchJobExpirePurge { retain_versions: -1, ..Default::default() }, ..Default::default() };
    assert!(negative_retain.ensure_valid().unwrap_err().to_string().contains("retainVersions must be >= 0"));

    let backwards_size: BatchJobExpireFilter = serde_json::from_str(r#"{"type":"object","size":{"lessThan":1024,"greaterThan":2048}}"#).unwrap();
    assert!(backwards_size.ensure_valid().unwrap_err().to_string().contains("invalid batch-job size filter"));

    let future_date = BatchJobExpireFilter { type_: BATCH_JOB_EXPIRE_OBJECT.to_string(), created_before: Some(Timestamp::from_secs_nanos(4_000_000_000, 0)), ..Default::default() };
    assert!(future_date.ensure_valid().unwrap_err().to_string().contains("CreatedBefore is in the future"));
}

#[test]
fn a_refused_rule_points_at_the_line_of_the_file_it_was_read_from() {
    let rule = BatchJobExpireFilter { type_: "everything".to_string(), line: 12, col: 3, ..Default::default() };
    let error = rule.ensure_valid().unwrap_err().to_string();
    assert!(error.contains("12") && error.contains("3"), "the yaml position of the rule is part of the refusal: {error}");
}

#[test]
fn the_metadata_of_a_rule_never_refuses_a_delete_marker() {
    let now = Timestamp::now();
    let rule = BatchJobExpireFilter { type_: BATCH_JOB_EXPIRE_DELETED.to_string(), metadata: vec![BatchJobKV { key: "x-amz-meta-owner".to_string(), value: "team".to_string(), ..Default::default() }], ..Default::default() };

    assert!(rule.matches(&ObjectInfo { name: "a.jpg".to_string(), delete_marker: true, ..Default::default() }, now), "a marker carries no metadata, so a rule that names metadata expires it like any other marker");
}

#[test]
fn an_x_amz_meta_header_of_the_version_answers_the_rule_that_names_it() {
    let now = Timestamp::now();
    let rule = BatchJobExpireFilter { type_: BATCH_JOB_EXPIRE_OBJECT.to_string(), metadata: vec![BatchJobKV { key: "x-amz-meta-owner".to_string(), value: "team".to_string(), ..Default::default() }], ..Default::default() };

    let kept = ObjectInfo { name: "a.jpg".to_string(), user_defined: headers(&[("content-type", "text/plain"), ("x-amz-meta-owner", "team")]), ..Default::default() };
    assert!(rule.matches(&kept, now), "the user metadata of the version answers the rule, among the standard headers it also carries");
    assert!(!rule.matches(&ObjectInfo { name: "a.jpg".to_string(), user_defined: headers(&[("content-type", "text/plain")]), ..Default::default() }, now), "the version carries none of the metadata the rule names");
}

#[test]
fn a_deleted_rule_refuses_metadata_as_well_as_tags() {
    let with_metadata = BatchJobExpireFilter { type_: BATCH_JOB_EXPIRE_DELETED.to_string(), metadata: vec![BatchJobKV { key: "x-amz-meta-owner".to_string(), value: "team".to_string(), ..Default::default() }], ..Default::default() };
    assert!(with_metadata.ensure_valid().unwrap_err().to_string().contains("delete type filter can\'t have tags or metadata"), "a marker has no metadata to match, so the rule is refused at submission instead of matching nothing");
}
