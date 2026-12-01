//! The conditional headers of GET and HEAD: which combination answers 304, which answers 412, and the object headers the
//! refusal carries with it.
use super::*;
use http::{HeaderName, HeaderValue};
use s3lite_time::Timestamp;

const STORED: &str = "Tue, 14 Nov 2023 22:13:20 GMT";

fn object(etag: &str) -> ObjectInfo {
    ObjectInfo { e_tag: etag.to_string(), mod_time: Timestamp::from_unix(1_700_000_000, 0).expect("an instant in range"), ..Default::default() }
}

fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
    let mut map = HeaderMap::new();
    for (name, value) in pairs {
        map.insert(HeaderName::from_bytes(name.as_bytes()).expect("a valid header name"), HeaderValue::from_str(value).expect("a valid header value"));
    }
    map
}

#[test]
fn the_etag_the_client_already_has_answers_not_modified() {
    let answer = not_modified(&headers(&[("if-none-match", "\"5b3c2a8-3\"")]), &object("5b3c2a8-3"), "us-east-1").expect("the stored ETag is the one the client names");
    assert_eq!(answer.code().as_str(), "NotModified");
    assert_eq!(answer.status_code(), Some(http::StatusCode::NOT_MODIFIED));
}

#[test]
fn a_star_in_if_none_match_matches_any_object() {
    assert!(not_modified(&headers(&[("if-none-match", "*")]), &object("anything"), "us-east-1").is_some(), "AWS treats a star as a match with every ETag");
}

#[test]
fn an_if_none_match_of_another_etag_lets_the_read_go_on() {
    assert!(not_modified(&headers(&[("if-none-match", "\"00000000\"")]), &object("5b3c2a8-3"), "us-east-1").is_none());
}

#[test]
fn an_if_modified_since_of_the_stored_second_answers_not_modified() {
    assert!(not_modified(&headers(&[("if-modified-since", STORED)]), &object("5b3c2a8-3"), "us-east-1").is_some(), "the header carries whole seconds, so the stored second is not newer");
}

#[test]
fn an_if_modified_since_one_second_older_lets_the_read_go_on() {
    assert!(not_modified(&headers(&[("if-modified-since", "Tue, 14 Nov 2023 22:13:19 GMT")]), &object("5b3c2a8-3"), "us-east-1").is_none(), "the object was modified after the time the client names");
}

#[test]
fn an_unparsable_date_is_not_a_condition_at_all() {
    assert!(not_modified(&headers(&[("if-modified-since", "not a date")]), &object("5b3c2a8-3"), "us-east-1").is_none());
    assert!(failed(&headers(&[("if-unmodified-since", "not a date")]), &object("5b3c2a8-3"), "us-east-1").is_none());
}

#[test]
fn an_if_match_of_another_etag_answers_precondition_failed() {
    let answer = failed(&headers(&[("if-match", "\"00000000\"")]), &object("5b3c2a8-3"), "us-east-1").expect("the client asked for a version that is not there");
    assert_eq!(answer.code(), from_code(ERR_PRECONDITION_FAILED).code());
    assert_eq!(answer.status_code(), Some(http::StatusCode::PRECONDITION_FAILED));
}

#[test]
fn an_if_match_of_the_stored_etag_lets_the_read_go_on() {
    assert!(failed(&headers(&[("if-match", "\"5b3c2a8-3\"")]), &object("5b3c2a8-3"), "us-east-1").is_none());
    assert!(failed(&headers(&[("if-match", "*")]), &object("5b3c2a8-3"), "us-east-1").is_none(), "a star matches every ETag");
}

#[test]
fn an_if_unmodified_since_not_after_the_object_answers_precondition_failed() {
    assert!(failed(&headers(&[("if-unmodified-since", "Tue, 14 Nov 2023 22:13:19 GMT")]), &object("5b3c2a8-3"), "us-east-1").is_some(), "the object was modified after the time the client names, so it is not unmodified");
    assert!(failed(&headers(&[("if-unmodified-since", STORED)]), &object("5b3c2a8-3"), "us-east-1").is_none(), "an object modified in the very second of the header was not modified after it");
    assert!(failed(&headers(&[("if-unmodified-since", "Tue, 14 Nov 2023 22:13:21 GMT")]), &object("5b3c2a8-3"), "us-east-1").is_none(), "the object is older than the time the client names");
}

#[test]
fn if_match_is_the_condition_that_counts_when_both_etag_conditions_are_sent() {
    let both = headers(&[("if-match", "\"5b3c2a8-3\""), ("if-unmodified-since", STORED)]);
    assert!(failed(&both, &object("5b3c2a8-3"), "us-east-1").is_none(), "a matching If-Match makes If-Unmodified-Since moot (AWS ignores it when If-Match is present)");
}

#[test]
fn the_weak_and_the_quoted_spelling_of_an_etag_are_the_same_etag() {
    assert!(is_etag_equal("\"5b3c2a8-3\"", "5b3c2a8-3"));
    assert!(is_etag_equal("5b3c2a8-3", "\"5b3c2a8-3\""));
    assert!(!is_etag_equal("5b3c2a8-3", "5b3c2a8-4"));
}

#[test]
fn an_object_modified_in_the_stored_second_counts_as_modified_from_the_next_second_on() {
    let stored = Timestamp::from_unix(1_700_000_000, 0).expect("an instant in range");
    let earlier = Timestamp::from_unix(1_700_000_000 - 1, 0).expect("an instant in range");
    assert!(modified_since(stored, earlier), "one second after the time of the header the object counts as modified");
    assert!(!modified_since(stored, stored), "the header carries whole seconds, so an object of that very second is not modified after it");
    assert!(!modified_since(stored, stored + Duration::from_secs(1)), "an object older than the header is not modified since it");
}

#[test]
fn the_refusal_carries_the_headers_of_the_object_it_refuses() {
    let stored = Timestamp::from_unix(1_700_000_000, 0).expect("an instant in range");
    let oi = ObjectInfo {
        e_tag: "5b3c2a8-3".to_string(),
        mod_time: stored,
        version_id: "v-9".to_string(),
        expires: stored + Duration::from_secs(60),
        cache_control: "no-cache".to_string(),
        ..Default::default()
    };
    let answer = with_headers(from_code(ERR_PRECONDITION_FAILED), &oi, "us-east-1");
    let sent = answer.headers().expect("a 304 or 412 carries the headers of the object");
    let shown = |name: &str| sent.get(name).and_then(|value| value.to_str().ok());
    let expiry = (stored + Duration::from_secs(60)).to_http_date();
    assert_eq!(shown("ETag"), Some("\"5b3c2a8-3\""), "the stored ETag is answered in the quoted spelling S3 uses");
    assert_eq!(shown("Last-Modified"), Some(stored.to_http_date().as_str()), "the modification time is an HTTP date");
    assert_eq!(shown("x-amz-version-id"), Some("v-9"), "the version of the object the client asked about is named");
    assert_eq!(shown("Cache-Control"), Some("no-cache"), "the cache control of the object is repeated in the refusal");
    assert_eq!(shown("Expires"), Some(expiry.as_str()), "the object names an expiry, so the refusal shows it");
    assert_eq!(shown("content-type"), Some("application/xml"), "the body of the refusal is an error document");
}

#[test]
fn a_header_the_object_does_not_have_is_not_answered() {
    let answer = with_headers(status_only("NotModified", http::StatusCode::NOT_MODIFIED), &ObjectInfo::default(), "us-east-1");
    let sent = answer.headers().expect("the answer always carries the headers it has");
    assert!(!sent.contains_key("ETag"), "an object with no ETag answers no ETag");
    assert!(!sent.contains_key("x-amz-version-id"), "an unversioned object answers no version id");
    assert!(!sent.contains_key("Expires"), "an object with no expiry answers no Expires");
    assert!(!sent.contains_key("Cache-Control"));
    assert!(sent.contains_key("Last-Modified"), "the modification time is always shown");
}
