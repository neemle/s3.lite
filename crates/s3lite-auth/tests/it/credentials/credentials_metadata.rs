use s3lite_auth::auth::*;
use s3lite_time::Timestamp;
use serde_json::{Value, json};
use std::io::Read;
use crate::credentials::pattern::Pattern;

#[test]
fn access_key_maps_random_bytes_onto_the_table() {
    let mut source = Pattern((0u8..=255).cycle().take(40).collect());
    let key = generate_access_key(20, Some(&mut source)).unwrap();
    assert_eq!(key, "0123456789ABCDEFGHIJ");
    let mut source = Pattern(vec![36, 37, 71, 72]);
    assert_eq!(generate_access_key(4, Some(&mut source)).unwrap(), "01Z0");
}

#[test]
fn access_key_defaults_to_the_maximum_length() {
    let mut source = Pattern(vec![0; 20]);
    assert_eq!(generate_access_key(0, Some(&mut source)).unwrap(), "0".repeat(20));
    let mut source = Pattern(vec![1; 20]);
    assert_eq!(generate_access_key(-5, Some(&mut source)).unwrap(), "1".repeat(20));
}

#[test]
fn access_key_rejects_short_lengths_and_failing_readers() {
    let error = generate_access_key(2, None).unwrap_err();
    assert_eq!(error.to_string(), "auth: access key length is too short");
    let mut source = Pattern(vec![0; 3]);
    let error = generate_access_key(5, Some(&mut source)).unwrap_err();
    assert_eq!(error.to_string(), "pattern exhausted");
}

#[test]
fn random_access_keys_are_alphanumeric_and_distinct() {
    let first = generate_access_key(ACCESS_KEY_MAX_LEN as isize, None).unwrap();
    let second = generate_access_key(ACCESS_KEY_MAX_LEN as isize, None).unwrap();
    assert_eq!(first.len(), 20);
    assert!(first.bytes().all(|byte| ALPHA_NUMERIC_TABLE.as_bytes().contains(&byte)));
    assert_ne!(first, second);
}

#[test]
fn secret_key_is_unpadded_base64_with_slash_replaced() {
    let mut source = Pattern(vec![0xff; 30]);
    let key = generate_secret_key(40, Some(&mut source)).unwrap();
    assert_eq!(key.len(), 40);
    assert_eq!(key, "+".repeat(40), "0xff bytes encode to '/' which becomes '+'");
    let mut source = Pattern(vec![0; 6]);
    assert_eq!(generate_secret_key(8, Some(&mut source)).unwrap(), "A".repeat(8));
}

#[test]
fn secret_key_defaults_and_errors() {
    let mut source = Pattern(vec![0; 30]);
    assert_eq!(generate_secret_key(0, Some(&mut source)).unwrap().len(), 40);
    let mut source = Pattern(vec![0; 30]);
    assert_eq!(generate_secret_key(-1, Some(&mut source)).unwrap().len(), 40);
    let error = generate_secret_key(7, None).unwrap_err();
    assert_eq!(error.to_string(), "auth: secret key length is too short");
    let mut source = Pattern(vec![0; 2]);
    assert!(generate_secret_key(8, Some(&mut source)).is_err());
    let random = generate_secret_key(40, None).unwrap();
    assert_eq!(random.len(), 40);
    assert!(!random.contains('/'));
}

#[test]
fn generate_credentials_returns_max_length_keys() {
    let (ak, sk) = generate_credentials().unwrap();
    assert_eq!((ak.len(), sk.len()), (20, 40));
    assert!(is_access_key_valid(&ak) && is_secret_key_valid(&sk));
}

#[test]
fn create_credentials_validates_lengths() {
    let creds = create_credentials("abc", "12345678").unwrap();
    assert_eq!(
        (creds.access_key.as_str(), creds.secret_key.as_str(), creds.status.as_str()),
        ("abc", "12345678", "on")
    );
    assert_eq!(creds.expiration, time_sentinel());
    let error = create_credentials("ab", "12345678").unwrap_err();
    assert_eq!(error.to_string(), "access key length should be between 3 and 20");
    let error = create_credentials("abc", "1234567").unwrap_err();
    assert_eq!(error.to_string(), "secret key length should be between 8 and 40");
}

#[test]
fn metadata_credentials_without_token_secret() {
    let mut metadata = serde_json::Map::new();
    let creds = create_new_credentials_with_metadata("AKEY", "secretkey", &mut metadata, "").unwrap();
    assert_eq!(creds.expiration, time_sentinel());
    assert_eq!(creds.session_token, "");
    assert!(metadata.is_empty(), "no claims are added without a token secret");
}

#[test]
fn metadata_credentials_enforce_the_maximum_lengths_too() {
    let mut metadata = serde_json::Map::new();
    let error = create_new_credentials_with_metadata(&"a".repeat(21), "secretkey", &mut metadata, "").unwrap_err();
    assert_eq!(error.to_string(), "access key length should be between 3 and 20");
    let error = create_new_credentials_with_metadata("AKEY", &"s".repeat(41), &mut metadata, "").unwrap_err();
    assert_eq!(error.to_string(), "secret key length should be between 8 and 40");
    let error = create_new_credentials_with_metadata("AK", "secretkey", &mut metadata, "").unwrap_err();
    assert!(error.to_string().contains("between 3 and 20"));
    let error = create_new_credentials_with_metadata("AKEY", "short", &mut metadata, "").unwrap_err();
    assert!(error.to_string().contains("between 8 and 40"));
}

#[test]
fn metadata_credentials_with_token_secret_carry_a_session_token() {
    let exp = Timestamp::now().timestamp() + 600;
    let mut metadata = serde_json::Map::new();
    metadata.insert("exp".into(), json!(exp));
    metadata.insert("parent".into(), json!("root"));
    let creds = create_new_credentials_with_metadata("AKEY", "secretkey", &mut metadata, "token-secret").unwrap();
    assert_eq!(creds.expiration.timestamp(), exp);
    assert_eq!(
        metadata["accessKey"], "AKEY",
        "the access key claim is written back into the metadata"
    );
    assert!(creds.is_temp() && creds.is_valid());
    let claims = extract_claims(&creds.session_token, "token-secret").unwrap();
    assert_eq!(claims.access_key, "AKEY");
    assert_eq!(claims.map_claims["parent"], "root");
    assert_eq!(claims.map_claims["exp"], exp);
}

#[test]
fn metadata_credentials_with_token_secret_require_a_usable_expiry() {
    let mut metadata = serde_json::Map::new();
    metadata.insert("exp".into(), json!("not-a-number"));
    assert!(create_new_credentials_with_metadata("AKEY", "secretkey", &mut metadata, "s").is_err());
    let mut metadata = serde_json::Map::new();
    metadata.insert("exp".into(), json!(-1));
    assert!(create_new_credentials_with_metadata("AKEY", "secretkey", &mut metadata, "s").is_err());
    let mut metadata = serde_json::Map::new();
    metadata.insert("exp".into(), json!(true));
    assert!(create_new_credentials_with_metadata("AKEY", "secretkey", &mut metadata, "s").is_err());
}

#[test]
fn metadata_credentials_without_exp_expire_at_the_zero_unix_time() {
    let mut metadata = serde_json::Map::new();
    let creds = create_new_credentials_with_metadata("AKEY", "secretkey", &mut metadata, "s").unwrap();
    assert_eq!(creds.expiration.timestamp(), 0);
    assert!(!creds.session_token.is_empty());
}

#[test]
fn an_expiry_beyond_the_calendar_is_an_error_not_a_panic() {
    let mut metadata = serde_json::Map::new();
    metadata.insert("exp".into(), json!(i64::MAX));
    let outcome = s3lite_testkit::catch_panic(|| create_new_credentials_with_metadata("AKEY", "secretkey", &mut metadata, "s"));
    let error = outcome.expect("must not panic").unwrap_err();
    assert_eq!(error.to_string(), "invalid token expiry");
}

#[test]
fn credentials_need_a_random_source_that_delivers_both_keys() {
    // the access key takes 20 bytes, the secret key 30 more
    let (access_key, secret_key) = generate_credentials_from(&mut Pattern(vec![0; 50])).unwrap();
    assert_eq!((access_key.len(), secret_key.len()), (20, 40));
    assert_eq!(generate_credentials_from(&mut Pattern(vec![0; 10])).unwrap_err().to_string(), "pattern exhausted");
    assert_eq!(generate_credentials_from(&mut Pattern(vec![0; 25])).unwrap_err().to_string(), "pattern exhausted");
    let mut claims = serde_json::Map::new();
    let error = get_new_credentials_with_metadata_from(&mut Pattern(vec![0; 3]), &mut claims, "secret").unwrap_err();
    assert_eq!(error.to_string(), "pattern exhausted");
}

#[test]
fn get_new_credentials_with_metadata_generates_keys_and_a_token() {
    let mut metadata = serde_json::Map::new();
    metadata.insert("exp".into(), json!(Timestamp::now().timestamp() + 60));
    let creds = get_new_credentials_with_metadata(&mut metadata, "secret").unwrap();
    assert_eq!((creds.access_key.len(), creds.secret_key.len()), (20, 40));
    assert_eq!(extract_claims(&creds.session_token, "secret").unwrap().access_key, creds.access_key);
}
