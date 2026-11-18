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
#[test]
fn sigv4_header_put_object() {
    let payload_hash = "44ce7dd67c959e0d3524ffac1771dfbba87d2b6b4b4e99e42034a8b803f8b072";
    assert_eq!(s3lite_s3client::s3utils::sum_sha256_hex(b"Welcome to Amazon S3."), payload_hash);
    let mut request = SignRequest {
        method: "PUT".into(),
        host: "examplebucket.s3.amazonaws.com".into(),
        path: "/test%24file.text".into(),
        query: vec![],
        headers: vec![
            ("Date".into(), "Fri, 24 May 2013 00:00:00 GMT".into()),
            ("x-amz-storage-class".into(), "REDUCED_REDUNDANCY".into()),
            ("x-amz-content-sha256".into(), payload_hash.into()),
        ],
    };
    sign_v4(&mut request, &SignParams::new(AK, SK, "", "us-east-1"), payload_hash, t());
    let auth = request.header("Authorization").unwrap();
    assert!(auth.contains("SignedHeaders=date;host;x-amz-content-sha256;x-amz-date;x-amz-storage-class"), "{}", auth);
    assert!(auth.ends_with("Signature=98ad721746da40c64f1a55b78f14c238d841ea1380cd77a1b5971af0ece108bd"), "{}", auth);
    assert!(auth.starts_with("AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request, "));
}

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

#[test]
fn sigv4_session_token_is_signed_and_anonymous_requests_stay_untouched() {
    let mut request = SignRequest { method: "GET".into(), host: "h".into(), path: "/".into(), ..Default::default() };
    sign_v4(&mut request, &SignParams::new(AK, SK, "TOKEN", "us-east-1"), EMPTY_SHA256, t());
    assert_eq!(request.header("x-amz-security-token"), Some("TOKEN"));
    assert!(request.header("Authorization").unwrap().contains("x-amz-security-token"));
    let mut anon = SignRequest { method: "GET".into(), host: "h".into(), path: "/".into(), ..Default::default() };
    sign_v4(&mut anon, &SignParams::new("", SK, "", "us-east-1"), EMPTY_SHA256, t());
    sign_v4(&mut anon, &SignParams::new(AK, "", "", "us-east-1"), EMPTY_SHA256, t());
    assert!(anon.headers.is_empty());
    sign_v2(&mut anon, "/", "", SK, t());
    assert!(anon.headers.is_empty());
    assert!(pre_sign_v4(&anon, &SignParams::new("", SK, "", "us-east-1"), 60, t()).is_empty());
    assert!(pre_sign_v2(&anon, "/", AK, "", 60).is_empty());
}

#[test]
fn presigned_v4_includes_session_token_and_signed_headers() {
    let request = SignRequest { method: "PUT".into(), host: "h".into(), path: "/b/o".into(), query: vec![("x".into(), "1".into())], headers: vec![("x-amz-meta-a".into(), "b".into())] };
    let q = pre_sign_v4(&request, &SignParams::new(AK, SK, "TOKEN", "eu-west-1"), 120, t());
    let get = |k: &str| q.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    assert_eq!(get("X-Amz-Algorithm"), Some("AWS4-HMAC-SHA256"));
    assert_eq!(get("X-Amz-Credential"), Some("AKIAIOSFODNN7EXAMPLE/20130524/eu-west-1/s3/aws4_request"));
    assert_eq!(get("X-Amz-Date"), Some("20130524T000000Z"));
    assert_eq!(get("X-Amz-Expires"), Some("120"));
    assert_eq!(get("X-Amz-SignedHeaders"), Some("host;x-amz-meta-a"));
    assert_eq!(get("X-Amz-Security-Token"), Some("TOKEN"));
    assert_eq!(get("x"), Some("1"));
    assert_eq!(get("X-Amz-Signature").unwrap().len(), 64);
}

// The seed signature covers the streaming marker and the (non content-length) headers; the chunk chain built on
// it is pinned against the AWS documentation vector in `signer::sigv4_streaming_chunks`.
#[test]
fn streaming_seed_signature_binds_the_streaming_marker() {
    let mut request = SignRequest {
        method: "PUT".into(),
        host: "s3.amazonaws.com".into(),
        path: "/examplebucket/chunkObject.txt".into(),
        query: vec![],
        headers: vec![("x-amz-storage-class".into(), "REDUCED_REDUNDANCY".into()), ("Content-Encoding".into(), "aws-chunked".into()), ("x-amz-decoded-content-length".into(), "66560".into()), ("Content-Length".into(), "66824".into())],
    };
    let seed = streaming_sign_v4(&mut request, &SignParams::new(AK, SK, "", "us-east-1"), t());
    assert_eq!(seed.len(), 64);
    assert!(request.header("Authorization").unwrap().ends_with(&format!("Signature={seed}")));
    assert_eq!(request.header("x-amz-content-sha256"), Some("STREAMING-AWS4-HMAC-SHA256-PAYLOAD"));
    let auth = request.header("Authorization").unwrap();
    assert!(auth.contains("SignedHeaders=content-encoding;host;x-amz-content-sha256;x-amz-date;x-amz-decoded-content-length;x-amz-storage-class,"), "{}", auth);
    // signing is deterministic and depends on the secret
    let mut again = request.clone();
    again.del_header("Authorization");
    assert_eq!(streaming_sign_v4(&mut again, &SignParams::new(AK, SK, "", "us-east-1"), t()), seed);
    assert_ne!(streaming_sign_v4(&mut again, &SignParams::new(AK, "other", "", "us-east-1"), t()), seed);
}

#[test]
fn streaming_size_counts_chunk_framing() {
    let terminator = 1 + 17 + 64 + 2 + 2; // "0;chunk-signature=<64 hex>\r\n\r\n"
    assert_eq!(streaming_size(0, 65536), terminator);
    let full_chunk = 5 + 17 + 64 + 2 + 65536 + 2; // "10000;chunk-signature=<64 hex>\r\n" data "\r\n"
    assert_eq!(streaming_size(65536, 65536), full_chunk + terminator);
    assert_eq!(streaming_size(65537, 65536), full_chunk + (1 + 17 + 64 + 2 + 1 + 2) + terminator);
}

#[test]
fn v2_signature_matches_an_independent_computation() {
    use base64::Engine as _;
    use hmac::{Hmac, Mac};
    let date = "Fri, 24 May 2013 00:00:00 GMT";
    let mut request = SignRequest {
        method: "PUT".into(),
        host: "johnsmith.s3.amazonaws.com".into(),
        path: "/photos/puppy.jpg".into(),
        query: vec![("versionId".into(), "3".into()), ("acl".into(), String::new()), ("ignored".into(), "x".into())],
        headers: vec![("Content-Type".into(), "image/jpeg".into()), ("Content-Md5".into(), "md5value".into()), ("X-Amz-Meta-B".into(), " two ".into()), ("x-amz-meta-a".into(), "one".into()), ("X-AMZ-META-A".into(), "again".into())],
    };
    sign_v2(&mut request, "/johnsmith/photos/puppy.jpg", AK, SK, t());
    assert_eq!(request.header("Date"), Some(date));
    let sts = format!("PUT\nmd5value\nimage/jpeg\n{date}\nx-amz-meta-a:one,again\nx-amz-meta-b:two\n/johnsmith/photos/puppy.jpg?acl&versionId=3");
    let mut mac = <Hmac<sha1::Sha1> as hmac::KeyInit>::new_from_slice(SK.as_bytes()).unwrap();
    mac.update(sts.as_bytes());
    let signal = base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes());
    assert_eq!(request.header("Authorization").unwrap(), format!("AWS {AK}:{signal}"));
    // with an x-amz-date header the date slot of the string to sign is empty
    let mut req2 = SignRequest { method: "GET".into(), host: "h".into(), path: "/b/o".into(), query: vec![], headers: vec![("X-Amz-Date".into(), date.into())] };
    sign_v2(&mut req2, "/b/o", AK, SK, t());
    let sts = format!("GET\n\n\n\nx-amz-date:{date}\n/b/o");
    let mut mac = <Hmac<sha1::Sha1> as hmac::KeyInit>::new_from_slice(SK.as_bytes()).unwrap();
    mac.update(sts.as_bytes());
    let signal = base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes());
    assert_eq!(req2.header("Authorization").unwrap(), format!("AWS {AK}:{signal}"));
}

#[test]
fn encoding_helpers() {
    assert_eq!(encode_path("a b/c+d~e_f-g.h"), "a%20b/c%2Bd~e_f-g.h");
    assert_eq!(encode_query_value("a/b c"), "a%2Fb%20c");
    assert_eq!(canonical_query(&[("b".into(), "2 3".into()), ("a".into(), "1".into()), ("a".into(), "0".into())]), "a=0&a=1&b=2%203");
    assert_eq!(canonical_query(&[]), "");
    assert_eq!(hex::encode(sum256(b"abc")), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    assert_eq!(hex::encode(sum_hmac(b"key", b"The quick brown fox jumps over the lazy dog")), "f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8");
    let mut r = SignRequest::default();
    r.set_header("A", "1");
    r.set_header("a", "2");
    assert_eq!(r.header("A"), Some("2"));
    assert_eq!(r.headers.len(), 1);
    r.del_header("a");
    assert!(r.header("A").is_none());
    let s = SigningScope::new("us-east-1", &t(), "s3").string_to_sign("canonical");
    assert!(s.starts_with("AWS4-HMAC-SHA256\n20130524T000000Z\n20130524/us-east-1/s3/aws4_request\n"));
    assert_eq!(SigningScope::new("eu", &t(), "sts").scope(), "20130524/eu/sts/aws4_request");
    assert_eq!(SigningScope::new("us-east-1", &t(), "s3").signing_key(SK).len(), 32);
}

#[test]
fn a_host_header_in_the_header_list_does_not_change_the_signed_host() {
    let mut with_host = SignRequest { method: "GET".into(), host: "h.example.com".into(), path: "/".into(), query: vec![], headers: vec![("Host".into(), "other.example.com".into()), ("x-amz-content-sha256".into(), EMPTY_SHA256.into())] };
    let mut without = SignRequest { headers: vec![("x-amz-content-sha256".into(), EMPTY_SHA256.into())], ..with_host.clone() };
    sign_v4(&mut with_host, &SignParams::new(AK, SK, "", "us-east-1"), EMPTY_SHA256, t());
    sign_v4(&mut without, &SignParams::new(AK, SK, "", "us-east-1"), EMPTY_SHA256, t());
    assert_eq!(with_host.header("Authorization"), without.header("Authorization"));
}
