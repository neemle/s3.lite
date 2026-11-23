//! Which versions a batch key rotation job takes: age, creation dates, tags, metadata and the KMS key of the version.
use s3lite_batch::batch_rotate::BatchKeyRotateFilter;
use s3lite_service_core::cmd::older_than;
use s3lite_types::cmd::FileInfo;
use s3lite_types::domain::types::batch_job_common_types::BatchJobKV;
use s3lite_xl_storage::cmd::mod_time;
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
use s3lite_time::Timestamp;

const ONE_HOUR_NANOS: i64 = 3_600_000_000_000;

fn pair(key: &str, value: &str) -> BatchJobKV {
    BatchJobKV { key: key.to_string(), value: value.to_string(), ..Default::default() }
}

fn version(mod_time: Timestamp, metadata: &[(&str, &str)]) -> FileInfo {
    FileInfo { mod_time, metadata: metadata.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect(), ..Default::default() }
}

fn long_ago() -> Timestamp {
    Timestamp::from_unix(1_000_000_000, 0).unwrap()
}

fn far_future() -> Timestamp {
    Timestamp::from_unix(4_000_000_000, 0).unwrap()
}

#[test]
fn a_filter_without_conditions_takes_every_version() {
    let filter = BatchKeyRotateFilter::default();
    assert!(filter.selects(&version(Timestamp::now(), &[])));
    assert!(filter.selects(&version(long_ago(), &[("x-amz-meta-a", "b")])));
}

#[test]
fn only_versions_inside_the_age_bounds_are_taken() {
    let young = version(Timestamp::now(), &[]);
    let old = version(long_ago(), &[]);

    let older_than = BatchKeyRotateFilter { older_than: ONE_HOUR_NANOS, ..Default::default() };
    assert!(!older_than.selects(&young));
    assert!(older_than.selects(&old));

    let newer_than = BatchKeyRotateFilter { newer_than: ONE_HOUR_NANOS, ..Default::default() };
    assert!(newer_than.selects(&young));
    assert!(!newer_than.selects(&old));
}

#[test]
fn created_after_takes_versions_written_after_that_date_and_created_before_those_written_before_it() {
    let moment = Timestamp::from_unix(1_700_000_000, 0).unwrap();
    let earlier = version(Timestamp::from_unix(1_600_000_000, 0).unwrap(), &[]);
    let later = version(Timestamp::from_unix(1_800_000_000, 0).unwrap(), &[]);

    let after = BatchKeyRotateFilter { created_after: moment, ..Default::default() };
    assert!(after.selects(&later));
    assert!(!after.selects(&earlier));

    let before = BatchKeyRotateFilter { created_before: moment, ..Default::default() };
    assert!(before.selects(&earlier));
    assert!(!before.selects(&later));

    let window = BatchKeyRotateFilter { created_after: long_ago(), created_before: far_future(), ..Default::default() };
    assert!(window.selects(&earlier) && window.selects(&later));
}

#[test]
fn the_tag_filter_takes_precedence_over_the_metadata_filter() {
    let filter = BatchKeyRotateFilter {
        tags: vec![pair("team", "blue*")],
        metadata: vec![pair("x-amz-meta-origin", "paris")],
        ..Default::default()
    };
    assert!(filter.selects(&version(Timestamp::now(), &[("X-Amz-Tagging", "team=blue-one&env=prod")])));
    assert!(!filter.selects(&version(Timestamp::now(), &[("X-Amz-Tagging", "team=red"), ("x-amz-meta-origin", "paris")])));
    assert!(!filter.selects(&version(Timestamp::now(), &[])), "a version without tags matches no tag filter");
    assert!(!filter.selects(&version(Timestamp::now(), &[("X-Amz-Tagging", "%%%")])), "tags that do not parse match nothing");
}

#[test]
fn the_metadata_filter_looks_at_user_metadata_and_standard_headers_only() {
    let filter = BatchKeyRotateFilter { metadata: vec![pair("x-amz-meta-origin", "paris"), pair("content-type", "text/*")], ..Default::default() };
    assert!(filter.selects(&version(Timestamp::now(), &[("x-amz-meta-origin", "paris")])));
    assert!(filter.selects(&version(Timestamp::now(), &[("content-type", "text/plain")])));
    assert!(!filter.selects(&version(Timestamp::now(), &[("x-amz-meta-origin", "rome"), ("content-type", "image/png")])));
    assert!(!filter.selects(&version(Timestamp::now(), &[("x-internal-origin", "paris")])));
}

#[test]
fn the_kms_key_filter_leaves_out_versions_encrypted_with_another_key() {
    let filter = BatchKeyRotateFilter { kms_key_id: "key-1".to_string(), ..Default::default() };
    assert!(filter.selects(&version(Timestamp::now(), &[("X-Amz-Server-Side-Encryption-Aws-Kms-Key-Id", "key-1")])));
    assert!(filter.selects(&version(Timestamp::now(), &[("X-Amz-Server-Side-Encryption-Aws-Kms-Key-Id", "arn:aws:kms:key-1")])));
    assert!(!filter.selects(&version(Timestamp::now(), &[("X-Amz-Server-Side-Encryption-Aws-Kms-Key-Id", "key-2")])));
    assert!(filter.selects(&version(Timestamp::now(), &[])), "a version without a recorded key is taken");
}
