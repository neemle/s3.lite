//! Session tokens: `JWTSignWithAccessKey` / `ExtractClaims` and the expiry arithmetic around them.
use base64::Engine as _;
use s3lite_auth::auth::{ExpAny, ExpToInt64, ExtractClaims, JWTSignWithAccessKey};
use s3lite_gostd::domain::kernel::gotime;
use serde_json::json;

fn payload_of(token: &str) -> String {
    let segment = token.split('.').nth(1).unwrap();
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(segment)
        .unwrap();
    String::from_utf8(bytes).unwrap()
}

#[test]
fn extract_claims_requires_a_token_and_a_secret() {
    assert_eq!(ExtractClaims("", "secret").unwrap_err().to_string(), "invalid argument");
    assert_eq!(ExtractClaims("a.b.c", "").unwrap_err().to_string(), "invalid argument");
}

#[test]
fn extract_claims_rejects_wrong_secrets_and_expired_tokens() {
    let mut m = serde_json::Map::new();
    m.insert("exp".into(), json!(gotime::Now().timestamp() - 10));
    let expired = JWTSignWithAccessKey("AKEY", &mut m, "the-secret").unwrap();
    assert_eq!(
        ExtractClaims(&expired, "the-secret").unwrap_err().to_string(),
        "Token is expired"
    );
    let mut m = serde_json::Map::new();
    let token = JWTSignWithAccessKey("AKEY", &mut m, "the-secret").unwrap();
    assert_eq!(ExtractClaims(&token, "the-secret").unwrap().AccessKey, "AKEY");
    assert_eq!(
        ExtractClaims(&token, "other").unwrap_err().to_string(),
        "signature is invalid"
    );
}

#[test]
fn session_token_claims_are_sorted_and_escaped_like_go() {
    let mut m = serde_json::Map::new();
    m.insert("z".into(), json!({"b": 1, "a": ["<&>"]}));
    m.insert("a".into(), json!("x\u{2028}y"));
    let token = JWTSignWithAccessKey("AK", &mut m, "s").unwrap();
    // '@' stands for the backslash of the JSON escapes
    let want = r#"{"a":"x@u2028y","accessKey":"AK","z":{"a":["@u003c@u0026@u003e"],"b":1}}"#.replace('@', "\\");
    assert_eq!(payload_of(&token), want);
}

#[test]
fn session_tokens_use_the_hs512_header() {
    let token = JWTSignWithAccessKey("AK", &mut serde_json::Map::new(), "s").unwrap();
    let header = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(token.split('.').next().unwrap())
        .unwrap();
    assert_eq!(header, br#"{"alg":"HS512","typ":"JWT"}"#);
}

#[test]
fn a_huge_duration_saturates_instead_of_overflowing() {
    let d = ExpToInt64(ExpAny::Duration(std::time::Duration::from_secs(u64::MAX))).unwrap();
    assert_eq!(d, i64::MAX);
}
