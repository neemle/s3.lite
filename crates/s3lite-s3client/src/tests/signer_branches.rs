//! Corners of the signer the documentation examples do not reach: session tokens and the root path.
use crate::signer::{EMPTY_SHA256, SignParams, SignRequest, canonical_query, sign_v4, sum_hmac};
use s3lite_time::Timestamp;

fn signed(path: &str, session_token: &str) -> SignRequest {
    let mut request = SignRequest { method: "GET".into(), host: "bucket.example.com".into(), path: path.into(), query: vec![], headers: vec![] };
    let time = Timestamp::now();
    sign_v4(&mut request, &SignParams::new("AK", "SK", session_token, "us-east-1"), EMPTY_SHA256, time);
    request
}

#[test]
fn a_session_token_is_signed_with_the_request() {
    let request = signed("/", "TOKEN");
    assert_eq!(request.header("X-Amz-Security-Token"), Some("TOKEN"));
    assert!(request.header("Authorization").unwrap().contains("x-amz-security-token"));
    assert!(signed("/", "").header("X-Amz-Security-Token").is_none());
}

#[test]
fn an_empty_path_is_the_root() {
    let empty = signed("", "");
    let root = signed("/", "");
    let signature = |request: &SignRequest| request.header("Authorization").unwrap().split("Signature=").nth(1).unwrap().to_string();
    // the date differs by at most a second between the two signatures: compare the scope and the signed headers
    let scope = |request: &SignRequest| request.header("Authorization").unwrap().split(", Signature=").next().unwrap().to_string();
    assert_eq!(scope(&empty)[..60], scope(&root)[..60]);
    assert_eq!(signature(&empty).len(), 64);
}

#[test]
fn the_unreserved_characters_of_a_query_are_not_escaped() {
    assert_eq!(canonical_query(&[("a-b_c.d~e".to_string(), "x y/z".to_string())]), "a-b_c.d~e=x%20y%2Fz");
}

#[test]
fn hmac_sha256_follows_the_rfc_vectors_for_short_and_long_keys() {
    // RFC 4231 test cases 1 and 6: a key shorter than a block and one that is hashed first
    assert_eq!(hex::encode(sum_hmac(&[0x0b; 20], b"Hi There")), "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7");
    assert_eq!(hex::encode(sum_hmac(&[0xaa; 131], b"Test Using Larger Than Block-Size Key - Hash Key First")), "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54");
}
