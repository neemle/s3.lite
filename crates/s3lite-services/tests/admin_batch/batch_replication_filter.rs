//! Which objects a batch replication job takes along. The pull and the push direction share one verdict of the tag and
//! metadata filters: an object is replicated when it matches them, and left out when it does not.
use s3lite_services::cmd::batch_handlers::replication_filter::ObjectFilter;
use s3lite_batch::batch_replicate::BatchReplicateFilter;
use s3lite_s3client::pkg::tags;
use s3lite_types::cmd::{FileInfo, ObjectInfo};
use s3lite_types::domain::types::batch_job_common_types::BatchJobKV;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_services::pkg::xtime;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::time::Duration;

fn pair(key: &str, value: &str) -> BatchJobKV {
    BatchJobKV { key: key.to_string(), value: value.to_string(), ..Default::default() }
}

fn filter_of(configure: impl FnOnce(&mut BatchReplicateFilter)) -> ObjectFilter {
    let mut filter = BatchReplicateFilter::default();
    configure(&mut filter);
    ObjectFilter::new(&filter)
}

fn object_with(tags: &str, headers: &[(&str, &str)]) -> ObjectInfo {
    ObjectInfo {
        mod_time: Timestamp::now(),
        user_tags: tags.to_string(),
        user_defined: headers.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect(),
        ..Default::default()
    }
}

fn version_with(tags: &str, headers: &[(&str, &str)], is_latest: bool) -> FileInfo {
    let mut metadata: HashMap<String, String> = headers.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect();
    if !tags.is_empty() {
        metadata.insert("X-Amz-Tagging".to_string(), tags.to_string());
    }
    FileInfo { mod_time: Timestamp::now(), metadata, is_latest, ..Default::default() }
}

#[test]
fn a_pull_takes_the_objects_that_match_the_tag_filter_and_leaves_the_others() {
    let filter = filter_of(|filter| filter.tags = vec![pair("team", "blue*")]);
    assert!(filter.selects_for_pull(&object_with("team=blue-one&env=prod", &[])));
    assert!(!filter.selects_for_pull(&object_with("team=red", &[])));
    assert!(!filter.selects_for_pull(&object_with("", &[])), "an object without tags matches no tag filter");
    assert!(!filter.selects_for_pull(&object_with("%%%not tags%%%", &[])), "tags that do not parse match nothing");
}

#[test]
fn a_pull_takes_the_objects_that_match_the_metadata_filter_and_leaves_the_others() {
    let filter = filter_of(|filter| filter.metadata = vec![pair("x-amz-meta-origin", "paris")]);
    assert!(filter.selects_for_pull(&object_with("", &[("x-amz-meta-origin", "paris")])));
    assert!(!filter.selects_for_pull(&object_with("", &[("x-amz-meta-origin", "rome")])));
    assert!(!filter.selects_for_pull(&object_with("", &[("x-internal", "paris")])), "only user metadata and standard headers are looked at");
    assert!(!filter.selects_for_pull(&object_with("", &[])));
}

#[test]
fn a_pull_without_a_content_filter_takes_every_object() {
    let filter = filter_of(|_| {});
    assert!(filter.selects_for_pull(&object_with("", &[])));
    assert!(filter.selects_for_pull(&object_with("any=thing", &[("x-amz-meta-any", "thing")])));
}

#[test]
fn the_tag_filter_takes_precedence_over_the_metadata_filter() {
    let filter = filter_of(|filter| {
        filter.tags = vec![pair("team", "blue")];
        filter.metadata = vec![pair("x-amz-meta-origin", "paris")];
    });
    assert!(filter.selects_for_pull(&object_with("team=blue", &[])));
    assert!(!filter.selects_for_pull(&object_with("team=red", &[("x-amz-meta-origin", "paris")])));
}

#[test]
fn a_push_and_a_pull_agree_on_the_content_filters() {
    let filter = filter_of(|filter| filter.tags = vec![pair("team", "blue")]);
    for (tags, expected) in [("team=blue", true), ("team=red", false), ("", false)] {
        assert_eq!(filter.selects_for_pull(&object_with(tags, &[])), expected, "pull of {tags:?}");
        assert_eq!(filter.selects_for_push(&version_with(tags, &[], false), true), expected, "push of {tags:?}");
    }
    let filter = filter_of(|filter| filter.metadata = vec![pair("content-type", "text/*")]);
    for (header, expected) in [("text/plain", true), ("image/png", false)] {
        assert_eq!(filter.selects_for_pull(&object_with("", &[("content-type", header)])), expected);
        assert_eq!(filter.selects_for_push(&version_with("", &[("content-type", header)], false), true), expected);
    }
}

#[test]
fn a_push_without_a_content_filter_takes_every_version_between_clusters_and_the_latest_one_with_an_s3_service() {
    let filter = filter_of(|_| {});
    assert!(filter.selects_for_push(&version_with("", &[], false), false));
    assert!(filter.selects_for_push(&version_with("", &[], true), false));
    assert!(!filter.selects_for_push(&version_with("", &[], false), true));
    assert!(filter.selects_for_push(&version_with("", &[], true), true));
}

#[test]
fn the_age_and_the_dates_of_an_object_bound_the_selection_in_both_directions() {
    let old = Timestamp::from_unix(1_000_000_000, 0).unwrap();
    let hour = xtime::Duration(Duration::from_secs(3600));
    let checks: Vec<(ObjectFilter, bool)> = vec![
        // the object was written just now: it is younger than one hour and so not older than that
        (filter_of(|filter| filter.older_than = hour), false),
        (filter_of(|filter| filter.newer_than = hour), true),
        (filter_of(|filter| filter.created_after = Timestamp::from_unix(4_000_000_000, 0).unwrap()), false),
        (filter_of(|filter| filter.created_after = old), true),
        (filter_of(|filter| filter.created_before = old), false),
        (filter_of(|filter| filter.created_before = Timestamp::from_unix(4_000_000_000, 0).unwrap()), true),
    ];
    for (index, (filter, expected)) in checks.iter().enumerate() {
        assert_eq!(filter.selects_for_pull(&object_with("", &[])), *expected, "pull, filter {index}");
        assert_eq!(filter.selects_for_push(&version_with("", &[], true), false), *expected, "push, filter {index}");
    }
}

#[test]
fn a_filter_on_the_storage_class_alone_needs_no_stat_of_the_object() {
    assert!(filter_of(|filter| filter.metadata = vec![pair("X-Amz-Storage-Class", "STANDARD")]).only_storage_class());
    assert!(!filter_of(|filter| filter.metadata = vec![pair("x-amz-meta-a", "b")]).only_storage_class());
    assert!(!filter_of(|filter| filter.metadata = vec![pair("x-amz-storage-class", "A"), pair("x-amz-meta-a", "b")]).only_storage_class());
    assert!(!filter_of(|_| {}).only_storage_class());
    assert!(!filter_of(|_| {}).has_tags() && !filter_of(|_| {}).has_metadata());
}
