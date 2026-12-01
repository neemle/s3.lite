//! The listing helpers of the S3 surface: which bytes `encoding-type=url` escapes in a name, and the full URL a created
//! object is answered with (the scheme the proxy named, the scheme of the connection, or the bucket DNS style of a domain).

use super::api_utils::{get_object_location, s3_encode_name, s3_url_encode, should_escape};
use super::ReqHead;
use ::http::{HeaderMap, Method, Uri};

/// The head of a request to `target` from `host` ("" when the request names no host).
fn head(target: &str, host: &str, extra: &[(&str, &str)]) -> ReqHead {
    let mut headers = HeaderMap::new();
    if !host.is_empty() {
        headers.insert(::http::header::HOST, host.parse().expect("the host of a request is a header value"));
    }
    for (name, value) in extra {
        headers.insert(::http::header::HeaderName::from_bytes(name.as_bytes()).expect("the header name is a name"), value.parse().expect("the header value is a value"));
    }
    ReqHead::new(&Method::GET, &target.parse::<Uri>().expect("the target of a request is a uri"), &headers, "10.0.0.1:1234", false)
}

#[test]
fn the_name_of_a_listing_keeps_the_characters_a_url_path_may_carry() {
    for &byte in b"aZ09-_/*." {
        assert!(!should_escape(byte), "{} may stay in a name", byte as char);
    }
    for &byte in b" ~?#&+%\"'" {
        assert!(should_escape(byte), "{} has to be escaped", byte as char);
    }
}

#[test]
fn a_name_is_escaped_like_a_query_except_for_the_slash_and_the_star() {
    assert_eq!(s3_url_encode("photos/2024/a b.txt"), "photos/2024/a+b.txt", "a space becomes a plus and a path stays a path");
    assert_eq!(s3_url_encode("a*b?c"), "a*b%3Fc", "the star stays, the question mark does not");
    assert_eq!(s3_url_encode("~tilde"), "%7Etilde", "the tilde is escaped although a url path may carry it");
    assert_eq!(s3_url_encode("e\u{e9}"), "e%C3%A9", "both bytes of a utf-8 name are escaped");
    assert_eq!(s3_url_encode(""), "", "an empty name escapes to nothing");
}

#[test]
fn a_name_is_only_escaped_when_the_call_asked_for_the_url_encoding() {
    assert_eq!(s3_encode_name("a b", "url"), "a+b");
    assert_eq!(s3_encode_name("a b", "URL"), "a+b", "the encoding type is matched without its case");
    assert_eq!(s3_encode_name("a b", ""), "a b", "without an encoding type the name is answered as it is");
    assert_eq!(s3_encode_name("a b", "text"), "a b");
}

#[test]
fn the_location_of_an_object_without_a_host_is_the_path_of_the_request() {
    let request_head = head("/photos/2024/a.txt", "", &[]);
    assert_eq!(get_object_location(&request_head, false, &[], "photos", "2024/a.txt"), "/photos/2024/a.txt", "a unit test request has no host, so only the path is answered");
}

#[test]
fn the_location_of_an_object_follows_the_scheme_of_the_proxy_or_of_the_connection() {
    let request_head = head("/photos/a.txt?versionId=null", "minio.example.com", &[]);
    assert_eq!(get_object_location(&request_head, false, &[], "photos", "a.txt"), "http://minio.example.com/photos/a.txt", "a plain connection answers an http url");
    assert_eq!(get_object_location(&request_head, true, &[], "photos", "a.txt"), "https://minio.example.com/photos/a.txt", "a tls connection answers an https url");

    let proxied = head("/photos/a.txt", "minio.example.com", &[("x-forwarded-proto", "HTTPS")]);
    assert_eq!(get_object_location(&proxied, false, &[], "photos", "a.txt"), "https://minio.example.com/photos/a.txt", "the proxy names the scheme the client spoke, and it wins over the connection");
}

#[test]
fn a_bucket_addressed_as_a_subdomain_is_located_without_its_name_in_the_path() {
    let request_head = head("/photos/a.txt", "photos.example.com", &[]);
    let domains = ["example.com".to_string()];
    assert_eq!(get_object_location(&request_head, false, &domains, "photos", "a.txt"), "http://photos.example.com/a.txt", "the bucket is already in the host, so the path starts at the object");
    assert_eq!(get_object_location(&request_head, false, &["other.com".to_string()], "photos", "a.txt"), "http://photos.example.com/photos/a.txt", "another domain does not change the path");
}