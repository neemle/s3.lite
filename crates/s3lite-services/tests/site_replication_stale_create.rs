//! upstream #241: a replayed or stale bucket create must not resurrect a bucket that was deleted on this site.
//! The receiving site compares the create time with the deletion tombstone (`.minio.sys/buckets/.deleted/<bucket>`).
use anyhow::anyhow;
use s3lite_site_repl::site_replication::{ERR_SR_STALE_BUCKET_CREATE, is_stale_bucket_create};
use s3lite_types::reloc::api_errors::ERR_SITE_REPLICATION_INVALID_REQUEST;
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

fn at(secs: i64) -> Timestamp {
    Timestamp::from_unix(secs, 0).expect("timestamp")
}

#[test]
fn a_create_older_than_the_deletion_is_stale() {
    // site A deleted the bucket at 2000; site B replays the create it made at 1000
    assert!(is_stale_bucket_create(at(1000), at(2000)));
}

#[test]
fn a_create_newer_than_the_deletion_is_a_real_recreate() {
    assert!(!is_stale_bucket_create(at(3000), at(2000)));
}

#[test]
fn a_create_at_the_instant_of_the_deletion_wins_like_in_the_status_view() {
    // the status view calls a bucket deleted only when the deletion is strictly newer
    assert!(!is_stale_bucket_create(at(2000), at(2000)));
}

#[test]
fn a_create_without_a_usable_time_cannot_bypass_the_tombstone() {
    assert!(is_stale_bucket_create(Timestamp::default(), at(2000)));
    // what the admin handler substitutes when the createdAt form value does not parse
    assert!(is_stale_bucket_create(Timestamp::epoch(), at(2000)));
}

#[test]
fn without_a_tombstone_every_create_is_accepted() {
    assert!(!is_stale_bucket_create(at(1000), Timestamp::default()));
    assert!(!is_stale_bucket_create(Timestamp::default(), Timestamp::default()));
    assert!(!is_stale_bucket_create(Timestamp::epoch(), Timestamp::default()));
}

#[test]
fn the_error_is_a_site_replication_invalid_request() {
    let error = anyhow::Error::new(ERR_SR_STALE_BUCKET_CREATE.clone());
    assert!(error.to_string().contains("older than the bucket deletion"), "{error}");
    assert_eq!(ERR_SR_STALE_BUCKET_CREATE.code, ERR_SITE_REPLICATION_INVALID_REQUEST);
}
