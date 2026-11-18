//! More signer conformance vectors (AWS documentation examples) and signer helper behaviour.
use s3lite_time::Timestamp;
use chrono::{DateTime, Utc};
use s3lite_s3client::signer::*;

const AK: &str = "AKIAIOSFODNN7EXAMPLE";
const SK: &str = "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY";

fn t() -> Timestamp {
    DateTime::parse_from_rfc3339("2013-05-24T00:00:00Z").unwrap().with_timezone(&Utc).into()
}

// https://docs.aws.amazon.com/AmazonS3/latest/API/sig-v4-header-based-auth.html (PUT Object)
// https://docs.aws.amazon.com/AmazonS3/latest/API/sig-v4-header-based-auth.html (GET Bucket Lifecycle)
#[test]
fn sigv4_header_get_lifecycle() {
    let mut request = SignRequest { method: "GET".into(), host: "examplebucket.s3.amazonaws.com".into(), path: "/".into(), query: vec![("lifecycle".into(), String::new())], headers: vec![("x-amz-content-sha256".into(), EMPTY_SHA256.into())] };
    sign_v4(&mut request, &SignParams::new(AK, SK, "", "us-east-1"), EMPTY_SHA256, t());
    assert!(request.header("Authorization").unwrap().ends_with("Signature=fea454ca298b7da1c68078a5d1bdbfbbe0d65c699e0f91ac7a200a0136783543"));
}

// https://docs.aws.amazon.com/AmazonS3/latest/API/sig-v4-header-based-auth.html (GET Bucket, list objects)
#[test]
fn sigv4_header_list_objects() {
    let mut request = SignRequest {
        method: "GET".into(),
        host: "examplebucket.s3.amazonaws.com".into(),
        path: "/".into(),
        query: vec![("max-keys".into(), "2".into()), ("prefix".into(), "J".into())],
        headers: vec![("x-amz-content-sha256".into(), EMPTY_SHA256.into())],
    };
    sign_v4(&mut request, &SignParams::new(AK, SK, "", "us-east-1"), EMPTY_SHA256, t());
    assert!(request.header("Authorization").unwrap().ends_with("Signature=34b48302e7b5fa45bde8084f4b7868a86f0a534bc59db6670ed5711ef69dc6f7"));
}

// The seed signature covers the streaming marker and the (non content-length) headers; the chunk chain built on
// it is pinned against the AWS documentation vector in `signer::sigv4_streaming_chunks`.
#[test]
fn a_host_header_in_the_header_list_does_not_change_the_signed_host() {
    let mut with_host = SignRequest { method: "GET".into(), host: "h.example.com".into(), path: "/".into(), query: vec![], headers: vec![("Host".into(), "other.example.com".into()), ("x-amz-content-sha256".into(), EMPTY_SHA256.into())] };
    let mut without = SignRequest { headers: vec![("x-amz-content-sha256".into(), EMPTY_SHA256.into())], ..with_host.clone() };
    sign_v4(&mut with_host, &SignParams::new(AK, SK, "", "us-east-1"), EMPTY_SHA256, t());
    sign_v4(&mut without, &SignParams::new(AK, SK, "", "us-east-1"), EMPTY_SHA256, t());
    assert_eq!(with_host.header("Authorization"), without.header("Authorization"));
}
