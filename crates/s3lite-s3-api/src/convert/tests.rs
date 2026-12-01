use super::*;
use s3lite_time::Timestamp;
use s3s::dto::ETag;
use std::time::{Duration, SystemTime};

#[test]
fn a_stored_instant_reaches_s3s_as_the_same_instant() {
    let stored = Timestamp::from_unix(1_700_000_000, 250_000_000).expect("an instant in range");
    let wanted = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000) + Duration::from_millis(250);
    assert_eq!(ts(&stored), s3s::dto::Timestamp::from(wanted));
}

#[test]
fn a_stored_etag_becomes_a_strong_etag_without_its_quotes() {
    assert_eq!(etag("\"9a0364b9e99bb480dd255f745a68fc3a\""), Some(ETag::Strong("9a0364b9e99bb480dd255f745a68fc3a".to_string())));
    assert_eq!(etag("5b3c2a8-3"), Some(ETag::Strong("5b3c2a8-3".to_string())), "a multipart ETag keeps its part count");
    assert_eq!(etag(""), None, "an object without an ETag has no header");
    assert_eq!(etag("\"\""), None, "quotes alone are no ETag");
}

#[test]
fn an_empty_string_is_no_field_at_all() {
    assert_eq!(non_empty("eu-west-1"), Some("eu-west-1".to_string()));
    assert_eq!(non_empty(""), None);
}