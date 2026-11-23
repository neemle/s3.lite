//! The helpers of the S3 surface: URL encoding of names in listings and the location of a created object.
use ::http::{HeaderMap, HeaderName, HeaderValue, Method, Uri};
use s3lite_notify::internal::event::target;
use s3lite_service_core::cmd::{get_object_location, s3_encode_name, should_escape};
use s3lite_service_core::cmd::auth_types::ReqHead;
use s3lite_types::reloc::misc::{MAX_OBJECT_LIST, MAX_UPLOADS_LIST};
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

fn head(target: &str, headers: &[(&str, &str)], secure: bool) -> ReqHead {
    let mut map = HeaderMap::new();
    for (name, value) in headers {
        map.append(HeaderName::from_bytes(name.as_bytes()).unwrap(), HeaderValue::from_str(value).unwrap());
    }
    ReqHead::new(&Method::PUT, &target.parse::<Uri>().unwrap(), &map, "10.0.0.1:1234", secure)
}

#[test]
fn names_are_encoded_only_when_the_request_asks_for_url_encoding() {
    assert_eq!(s3_encode_name("a b/c~d*e+f", "url"), "a+b/c%7Ed*e%2Bf");
    assert_eq!(s3_encode_name("a b", "URL"), "a+b");
    assert_eq!(s3_encode_name("a b", ""), "a b");
    assert_eq!(s3_encode_name("a b", "base64"), "a b");
    assert_eq!(s3_encode_name("\u{e9}", "url"), "%C3%A9");
    assert!(should_escape(b' ') && should_escape(b'~') && !should_escape(b'a') && !should_escape(b'/') && !should_escape(b'*'));
}

#[test]
fn the_limits_of_a_listing_are_a_thousand_entries() {
    assert_eq!((MAX_OBJECT_LIST, MAX_UPLOADS_LIST), (1000, 1000));
}

#[test]
fn a_request_without_a_host_has_the_cleaned_path_as_its_location() {
    let request_head = head("/bucket//object/../key", &[], false);
    assert_eq!(get_object_location(&request_head, false, &[], "bucket", "key"), "/bucket/key");
}

#[test]
fn the_location_of_an_object_names_the_scheme_the_host_and_the_path() {
    let request_head = head("/bucket/key", &[("host", "s3.example.com")], false);
    assert_eq!(get_object_location(&request_head, false, &[], "bucket", "key"), "http://s3.example.com/bucket/key");
    assert_eq!(get_object_location(&request_head, true, &[], "bucket", "key"), "https://s3.example.com/bucket/key");
    let forwarded = head("/bucket/key", &[("host", "s3.example.com"), ("x-forwarded-proto", "https")], false);
    assert_eq!(get_object_location(&forwarded, false, &[], "bucket", "key"), "https://s3.example.com/bucket/key");
}

#[test]
fn with_a_domain_the_bucket_is_part_of_the_host_and_not_of_the_path() {
    let request_head = head("/key", &[("host", "bucket.s3.example.com")], false);
    let domains = vec!["other.example.com".to_string(), "s3.example.com".to_string()];
    assert_eq!(get_object_location(&request_head, false, &domains, "bucket", "key"), "http://bucket.s3.example.com/key");
    let unrelated = vec!["other.example.com".to_string()];
    assert_eq!(get_object_location(&request_head, false, &unrelated, "bucket", "key"), "http://bucket.s3.example.com/bucket/key");
}
