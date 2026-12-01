use super::*;
use crate::jwt_v4::signing_method::new_with_claims_json;
use crate::jwt_v4::{MapClaims, decode_segment, get_signing_method, new, new_with_claims};

fn method(alg: &str) -> Arc<dyn SigningMethod> {
    get_signing_method(alg).unwrap_or_else(|| panic!("{alg} is registered by default"))
}

#[test]
fn the_signing_string_is_the_encoded_header_and_payload() {
    let token = new(method("HS256").as_ref());
    let signing = token.signing_string();
    let (header, payload) = signing.split_once('.').expect("a signing string has two segments");
    assert_eq!(decode_segment(header).expect("the header decodes"), br#"{"alg":"HS256","typ":"JWT"}"#);
    assert_eq!(decode_segment(payload).expect("the payload decodes"), b"{}");
    assert_eq!(signing, "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.e30");
}

#[test]
fn a_token_built_from_claims_json_keeps_that_json_byte_for_byte() {
    let token = new_with_claims_json(method("HS256").as_ref(), br#"{"sub":"qwen"}"#.to_vec());
    assert_eq!(token.claims_json, br#"{"sub":"qwen"}"#);
    assert_eq!(token.claims, json_copy(r#"{"sub":"qwen"}"#));

    let signing = token.signing_string();
    let payload = signing.split('.').nth(1).expect("two segments");
    assert_eq!(decode_segment(payload).expect("the payload survives"), br#"{"sub":"qwen"}"#);
}

fn json_copy(text: &str) -> Value {
    serde_json::from_str(text).expect("the test writes json")
}

#[test]
fn a_token_without_claims_json_serializes_the_claims_it_holds() {
    let mut token = new(method("HS256").as_ref());
    token.claims_json = Vec::new();
    token.claims = json_copy(r#"{"aud":["a","b"],"iss":"s3"}"#);
    let signing = token.signing_string();
    let payload = signing.split('.').nth(1).expect("two segments");
    assert_eq!(
        String::from_utf8(decode_segment(payload).expect("the payload decodes")).expect("utf-8"),
        r#"{"aud":["a","b"],"iss":"s3"}"#,
        "the claims are re-encoded when no json was kept"
    );
}

#[test]
fn new_with_claims_takes_the_json_of_the_claims() {
    let mut claims = MapClaims::new();
    claims.insert("iss".to_string(), Value::String("s3lite".to_string()));
    let token = new_with_claims(method("HS384").as_ref(), &claims);
    assert_eq!(token.claims_json, br#"{"iss":"s3lite"}"#);
    assert_eq!(token.header["alg"], Value::String("HS384".to_string()));
    assert_eq!(token.header["typ"], Value::String("JWT".to_string()));
}

#[test]
fn every_key_spelling_signs_the_same_token_the_same_way() {
    let token = new(method("HS256").as_ref());
    let by_str = token.signed_string("secret").expect("a str key");
    let by_string = token.signed_string(String::from("secret")).expect("a String key");
    let by_vec = token.signed_string(b"secret".to_vec()).expect("a Vec key");
    let by_slice = token.signed_string(b"secret".as_slice()).expect("a slice key");
    let by_array = token.signed_string(b"secret").expect("an array key");
    let boxed: Box<dyn Any + Send + Sync> = Box::new(b"secret".to_vec());
    let by_box = token.signed_string(boxed).expect("an already boxed key");

    assert_eq!(by_str, by_string);
    assert_eq!(by_str, by_vec);
    assert_eq!(by_str, by_slice);
    assert_eq!(by_str, by_array);
    assert_eq!(by_str, by_box);

    let signing = token.signing_string();
    assert!(by_str.starts_with(&format!("{signing}.")), "the signed string is the signing string plus the signature");
    assert_eq!(by_str.split('.').count(), 3, "a signed token has three segments");
    let signature = by_str.split('.').nth(2).expect("the third segment");
    assert_eq!(decode_segment(signature).expect("the signature is base64url").len(), 32, "HS256 signs to a 32 byte mac");

    let other = token.signed_string("other").expect("another secret");
    assert_ne!(other.split('.').nth(2).expect("the third segment"), signature, "another secret signs differently");
}

#[test]
fn a_key_of_the_wrong_type_is_refused_when_the_token_is_signed() {
    let token = new(method("HS256").as_ref());
    let error = token.signed_string_with_key(&42u32).err().expect("a number is not a key");
    assert_eq!(error.to_string(), "key is of invalid type");
}

#[test]
fn the_debug_of_a_token_shows_only_what_a_log_may_show() {
    let token = new(method("HS256").as_ref());
    assert_eq!(format!("{token:?}"), r#"Token { Raw: "", Valid: false }"#);
}
