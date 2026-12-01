//! Which versions a replication job takes along: the age bounds, the tags and the metadata of its filter.
#![warn(unused_must_use)]
use super::*;
use crate::pkg::xtime;

// An object from November 2023: old enough to be outside every age bound a test sets.
const LONG_AGO: i64 = 1_700_000_000;

fn object(mod_time: i64) -> ObjectInfo {
    ObjectInfo { mod_time: Timestamp::from_unix(mod_time, 0).expect("a unix time is a timestamp"), ..Default::default() }
}

fn pair(key: &str, value: &str) -> BatchJobKV {
    BatchJobKV { key: key.to_string(), value: value.to_string(), ..Default::default() }
}

fn day() -> xtime::Duration {
    xtime::Duration(std::time::Duration::from_secs(86_400))
}

#[test]
fn a_filter_that_names_nothing_takes_every_object() {
    let selects = ObjectFilter::new(&BatchReplicateFilter::default());
    assert!(!selects.has_tags() && !selects.has_metadata(), "an empty filter asks nothing of the object");
    assert!(!selects.only_storage_class(), "and it is not a storage class filter");
    assert!(selects.selects_for_pull(&object(LONG_AGO)));
    assert!(selects.selects_for_pull(&ObjectInfo { mod_time: Timestamp::now(), ..Default::default() }));
}

#[test]
fn an_object_younger_than_the_older_than_bound_is_left_out() {
    let mut filter = BatchReplicateFilter { older_than: day(), ..Default::default() };
    let selects = ObjectFilter::new(&filter);

    assert!(!selects.selects_for_pull(&ObjectInfo { mod_time: Timestamp::now(), ..Default::default() }), "an object written now is not older than a day");
    assert!(selects.selects_for_pull(&object(LONG_AGO)), "an object from 2023 is");
    filter.older_than = xtime::Duration::default();
    assert!(ObjectFilter::new(&filter).selects_for_pull(&ObjectInfo { mod_time: Timestamp::now(), ..Default::default() }), "an unset bound excludes nothing");
}

#[test]
fn an_object_older_than_the_newer_than_bound_is_left_out() {
    let selects = ObjectFilter::new(&BatchReplicateFilter { newer_than: day(), ..Default::default() });

    assert!(!selects.selects_for_pull(&object(LONG_AGO)), "an object from 2023 is older than a day");
    assert!(selects.selects_for_pull(&ObjectInfo { mod_time: Timestamp::now(), ..Default::default() }));
}

#[test]
fn an_object_outside_the_creation_dates_of_the_filter_is_left_out() {
    let opens = ObjectFilter::new(&BatchReplicateFilter { created_after: Timestamp::from_unix(LONG_AGO + 3_600, 0).unwrap(), ..Default::default() });
    assert!(!opens.selects_for_pull(&object(LONG_AGO)), "written before the window opens");
    assert!(opens.selects_for_pull(&object(LONG_AGO + 7_200)), "written after it opens");

    let closes = ObjectFilter::new(&BatchReplicateFilter { created_before: Timestamp::from_unix(LONG_AGO - 3_600, 0).unwrap(), ..Default::default() });
    assert!(!closes.selects_for_pull(&object(LONG_AGO)), "written after the window closes");
}

#[test]
fn the_tag_filter_takes_an_object_that_carries_one_of_the_pairs() {
    let selects = ObjectFilter::new(&BatchReplicateFilter { tags: vec![pair("env", "prod")], ..Default::default() });
    assert!(selects.has_tags());

    let mut taken = object(LONG_AGO);
    taken.user_tags = "env=prod".to_string();
    assert!(selects.selects_for_pull(&taken));

    let mut other_value = object(LONG_AGO);
    other_value.user_tags = "env=dev".to_string();
    assert!(!selects.selects_for_pull(&other_value), "another value of the same tag is not a match");

    let other_key = object(LONG_AGO);
    assert!(!selects.selects_for_pull(&other_key), "an object with no tags matches no tag filter");

    let mut broken = object(LONG_AGO);
    broken.user_tags = "not-a-tag-list".to_string();
    assert!(!selects.selects_for_pull(&broken), "a tag text with no value is read as one tag with an empty value");

    let mut twice = object(LONG_AGO);
    twice.user_tags = "env=test&env=prod".to_string();
    assert!(!selects.selects_for_pull(&twice), "a tag text that names one key twice is not read at all: a replica carries it here exactly as its source wrote it");
}

#[test]
fn the_value_of_a_tag_filter_is_matched_as_a_wildcard() {
    let selects = ObjectFilter::new(&BatchReplicateFilter { tags: vec![pair("env", "pr*")], ..Default::default() });

    let mut taken = object(LONG_AGO);
    taken.user_tags = "env=production".to_string();
    assert!(selects.selects_for_pull(&taken), "pr* stands for every value starting with pr");

    let mut other = object(LONG_AGO);
    other.user_tags = "env=dev".to_string();
    assert!(!selects.selects_for_pull(&other));
}

#[test]
fn the_metadata_filter_looks_at_x_amz_meta_and_the_standard_headers_only() {
    let selects = ObjectFilter::new(&BatchReplicateFilter { metadata: vec![pair("x-amz-meta-team", "core")], ..Default::default() });
    assert!(selects.has_metadata());

    let mut taken = object(LONG_AGO);
    taken.user_defined.insert("x-amz-meta-team".to_string(), "core".to_string());
    assert!(selects.selects_for_pull(&taken));

    let mut custom = object(LONG_AGO);
    custom.user_defined.insert("x-custom-thing".to_string(), "core".to_string());
    assert!(!selects.selects_for_pull(&custom), "a header that is neither x-amz-meta nor a replicated one is not compared");

    let by_type = ObjectFilter::new(&BatchReplicateFilter { metadata: vec![pair("content-type", "core")], ..Default::default() });
    let mut standard = object(LONG_AGO);
    standard.user_defined.insert(xhttp::CONTENT_TYPE.to_string(), "core".to_string());
    assert!(by_type.selects_for_pull(&standard), "a replicated standard header is compared, its name matched case-insensitively");
}

#[test]
fn a_filter_of_the_storage_class_alone_is_answered_by_the_listing() {
    let only = ObjectFilter::new(&BatchReplicateFilter { metadata: vec![pair(xhttp::AMZ_STORAGE_CLASS, "WARM")], ..Default::default() });
    assert!(only.only_storage_class());

    let with_more = ObjectFilter::new(&BatchReplicateFilter { metadata: vec![pair(xhttp::AMZ_STORAGE_CLASS, "WARM"), pair("x-amz-meta-team", "core")], ..Default::default() });
    assert!(!with_more.only_storage_class(), "a second entry means the metadata of every version must be read");
}

#[test]
fn the_tag_filter_decides_before_the_metadata_filter() {
    let selects = ObjectFilter::new(&BatchReplicateFilter { tags: vec![pair("env", "prod")], metadata: vec![pair("x-amz-meta-team", "core")], ..Default::default() });

    let mut object = object(LONG_AGO);
    object.user_defined.insert("x-amz-meta-team".to_string(), "core".to_string());
    assert!(!selects.selects_for_pull(&object), "the tags decide, and the object carries no env=prod");

    object.user_tags = "env=prod".to_string();
    assert!(selects.selects_for_pull(&object));
}

#[test]
fn a_push_between_two_clusters_takes_every_version_when_nothing_is_filtered() {
    let selects = ObjectFilter::new(&BatchReplicateFilter::default());
    let mut version = FileInfo { mod_time: Timestamp::from_unix(LONG_AGO, 0).unwrap(), ..Default::default() };

    assert!(selects.selects_for_push(&version, false), "cluster to cluster: every version");
    assert!(!selects.selects_for_push(&version, true), "a mirror of an S3 service takes the latest version only");
    version.is_latest = true;
    assert!(selects.selects_for_push(&version, true));
}

#[test]
fn a_push_reads_the_tags_of_the_version_from_its_metadata() {
    let selects = ObjectFilter::new(&BatchReplicateFilter { tags: vec![pair("env", "prod")], ..Default::default() });
    let mut version = FileInfo { mod_time: Timestamp::from_unix(LONG_AGO, 0).unwrap(), is_latest: true, ..Default::default() };

    version.metadata.insert(xhttp::AMZ_OBJECT_TAGGING.to_string(), "env=prod".to_string());
    assert!(selects.selects_for_push(&version, false));

    version.metadata.remove(xhttp::AMZ_OBJECT_TAGGING);
    assert!(!selects.selects_for_push(&version, false), "a version whose tags are not carried is not taken by a tag filter");
}

#[test]
fn a_version_outside_the_age_bounds_is_neither_pushed_nor_pulled() {
    let selects = ObjectFilter::new(&BatchReplicateFilter { newer_than: day(), ..Default::default() });
    let version = FileInfo { mod_time: Timestamp::from_unix(LONG_AGO, 0).unwrap(), is_latest: true, ..Default::default() };

    assert!(!selects.selects_for_push(&version, false));
    assert!(!selects.selects_for_pull(&object(LONG_AGO)));
}
