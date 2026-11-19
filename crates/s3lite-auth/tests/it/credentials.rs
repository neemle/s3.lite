//! `auth::Credentials`, key validation and generation.
use s3lite_auth::auth::*;
use s3lite_time::Timestamp;
use serde_json::{json, Value};
use std::io::Read;

fn future() -> Timestamp {
    Timestamp::from_unix(Timestamp::now().timestamp() + 3600, 0).unwrap()
}

fn past() -> Timestamp {
    Timestamp::from_unix(Timestamp::now().timestamp() - 3600, 0).unwrap()
}

fn valid_creds() -> Credentials {
    Credentials {
        access_key: "AKEY".into(),
        secret_key: "secretkey".into(),
        ..Default::default()
    }
}

#[test]
fn constants_pin_the_documented_limits() {
    assert_eq!((ACCESS_KEY_MIN_LEN, ACCESS_KEY_MAX_LEN), (3, 20));
    assert_eq!((SECRET_KEY_MIN_LEN, SECRET_KEY_MAX_LEN), (8, 40));
    assert_eq!(ALPHA_NUMERIC_TABLE.len(), 36);
    assert_eq!(ALPHA_NUMERIC_TABLE_LEN, 36);
    assert_eq!(RESERVED_CHARS, "=,");
    assert_eq!((ACCOUNT_ON, ACCOUNT_OFF), ("on", "off"));
    assert_eq!(IAM_POLICY_CLAIM_NAME_SA, "sa-policy");
}

#[test]
fn sentinel_errors_carry_their_messages() {
    assert_eq!(
        CredentialError::InvalidAccessKeyLength.to_string(),
        "access key length should be between 3 and 20"
    );
    assert_eq!(
        CredentialError::InvalidSecretKeyLength.to_string(),
        "secret key length should be between 8 and 40"
    );
    assert_eq!(
        CredentialError::NoAccessKeyWithSecretKey.to_string(),
        "access key must be specified if secret key is specified"
    );
    assert_eq!(
        CredentialError::NoSecretKeyWithAccessKey.to_string(),
        "secret key must be specified if access key is specified"
    );
    assert_eq!(
        CredentialError::ContainsReservedChars.to_string(),
        "access key contains one of reserved characters '=' or ','"
    );
    assert_eq!(CredentialError::InvalidTokenExpiry.to_string(), "invalid token expiry");
}

#[test]
fn key_validation_checks_only_the_minimum_length() {
    assert!(!is_access_key_valid("ab"));
    assert!(is_access_key_valid("abc"));
    assert!(is_access_key_valid(&"x".repeat(64)), "no maximum is enforced");
    assert!(!is_secret_key_valid("1234567"));
    assert!(is_secret_key_valid("12345678"));
}

#[test]
fn reserved_characters_are_equals_and_comma() {
    assert!(contains_reserved_chars("a=b"));
    assert!(contains_reserved_chars("a,b"));
    assert!(!contains_reserved_chars("plain-key_1"));
    assert!(!contains_reserved_chars(""));
}

#[test]
fn anonymous_and_default_credentials() {
    let anon = anonymous_credentials();
    assert_eq!((anon.access_key.as_str(), anon.secret_key.as_str()), ("", ""));
    assert!(!anon.is_valid());
    let def = default_credentials();
    assert_eq!(
        (def.access_key.as_str(), def.secret_key.as_str()),
        (DEFAULT_ACCESS_KEY, DEFAULT_SECRET_KEY)
    );
    assert!(def.is_valid());
    assert_eq!(DEFAULT_ACCESS_KEY, "minioadmin");
}

#[test]
fn zero_time_is_year_one_and_sentinel_is_the_epoch() {
    assert_eq!(zero_time().timestamp(), -62135596800);
    assert_eq!(time_sentinel().timestamp(), 0);
    assert_eq!(Credentials::default().expiration, zero_time());
}

#[test]
fn string_joins_keys_token_and_expiry() {
    let mut credentials = valid_creds();
    assert_eq!(credentials.string(), "AKEY:secretkey");
    credentials.session_token = "tok".into();
    assert_eq!(credentials.string(), "AKEY:secretkey\ntok");
    credentials.expiration = Timestamp::from_unix(1_700_000_000, 0).unwrap();
    assert_eq!(credentials.to_string(), format!("AKEY:secretkey\ntok\n{}", credentials.expiration));
    assert!(credentials.to_string().ends_with("2023-11-14 22:13:20 UTC"));
    credentials.expiration = time_sentinel();
    assert_eq!(credentials.string(), "AKEY:secretkey\ntok", "the sentinel expiry is not printed");
}

#[test]
fn expiry_semantics() {
    let mut credentials = valid_creds();
    assert!(!credentials.is_expired() && !credentials.is_temp(), "zero expiry never expires");
    credentials.expiration = time_sentinel();
    assert!(!credentials.is_expired(), "sentinel expiry never expires");
    credentials.expiration = past();
    assert!(credentials.is_expired());
    credentials.expiration = future();
    assert!(!credentials.is_expired());
}

#[test]
fn temporary_needs_token_and_real_expiry() {
    let mut credentials = valid_creds();
    credentials.session_token = "tok".into();
    assert!(!credentials.is_temp(), "no expiry");
    credentials.expiration = time_sentinel();
    assert!(!credentials.is_temp(), "sentinel expiry");
    credentials.expiration = future();
    assert!(credentials.is_temp());
    credentials.session_token.clear();
    assert!(!credentials.is_temp(), "no token");
}

#[test]
fn service_account_and_implied_policy() {
    let mut credentials = valid_creds();
    assert!(!credentials.is_service_account() && !credentials.is_implied_policy());
    credentials.claims.insert("sa-policy".into(), json!("inherited-policy"));
    assert!(!credentials.is_service_account(), "a parent user is required");
    credentials.parent_user = "root".into();
    assert!(credentials.is_service_account() && credentials.is_implied_policy());
    credentials.claims.insert("sa-policy".into(), json!("embedded-policy"));
    assert!(credentials.is_service_account() && !credentials.is_implied_policy());
}

#[test]
fn validity_checks_status_lengths_and_expiry() {
    let mut credentials = valid_creds();
    assert!(credentials.is_valid());
    credentials.status = ACCOUNT_OFF.into();
    assert!(!credentials.is_valid());
    credentials.status = ACCOUNT_ON.into();
    assert!(credentials.is_valid());
    credentials.access_key = "ab".into();
    assert!(!credentials.is_valid());
    credentials.access_key = "AKEY".into();
    credentials.secret_key = "short".into();
    assert!(!credentials.is_valid());
    credentials.secret_key = "secretkey".into();
    credentials.expiration = past();
    assert!(!credentials.is_valid());
}

#[test]
fn equal_compares_keys_and_tokens_and_requires_a_valid_argument() {
    let credentials = valid_creds();
    assert!(credentials.equal(&valid_creds()));
    let mut changed_secret_credentials = valid_creds();
    changed_secret_credentials.secret_key = "secretkeY".into();
    assert!(!credentials.equal(&changed_secret_credentials), "same length, different secret");
    changed_secret_credentials.secret_key = "secretkey-longer".into();
    assert!(!credentials.equal(&changed_secret_credentials), "different length");
    let mut changed_access_credentials = valid_creds();
    changed_access_credentials.access_key = "OTHER".into();
    assert!(!credentials.equal(&changed_access_credentials));
    let mut fourth_credentials = valid_creds();
    fourth_credentials.session_token = "tok".into();
    assert!(!credentials.equal(&fourth_credentials), "token differs");
    let mut off = valid_creds();
    off.status = ACCOUNT_OFF.into();
    assert!(!credentials.equal(&off), "an invalid argument is never equal");
}

#[test]
fn json_uses_the_frozen_wire_names_and_omits_empty_values() {
    let mut credentials = valid_creds();
    credentials.expiration = Timestamp::from_unix(1_700_000_000, 0).unwrap();
    credentials.status = "on".into();
    credentials.groups = vec!["g1".into()];
    credentials.claims.insert("k".into(), json!(1));
    let value: Value = serde_json::to_value(&credentials).unwrap();
    assert_eq!(value["accessKey"], "AKEY");
    assert_eq!(value["secretKey"], "secretkey");
    assert_eq!(value["sessionToken"], "");
    assert_eq!(value["status"], "on");
    assert_eq!(value["groups"], json!(["g1"]));
    assert_eq!(value["claims"], json!({"k": 1}));
    for absent in ["parentUser", "name", "description", "comment"] {
        assert!(value.get(absent).is_none(), "{absent} must be omitted");
    }
    let back: Credentials = serde_json::from_value(value).unwrap();
    assert_eq!(back.expiration, credentials.expiration);
    assert_eq!(back.groups, credentials.groups);
    assert_eq!(back.claims, credentials.claims);
}

#[test]
fn json_defaults_missing_fields() {
    let parsed: Credentials = serde_json::from_str(r#"{"accessKey":"A","secretKey":"S"}"#).unwrap();
    assert_eq!((parsed.access_key.as_str(), parsed.secret_key.as_str()), ("A", "S"));
    assert_eq!(parsed.expiration, zero_time());
    assert!(parsed.claims.is_empty() && parsed.groups.is_empty());
}

#[test]
fn exp_to_int64_converts_every_spelling() {
    assert_eq!(exp_to_int64(ExpAny::String("42".into())).unwrap(), 42);
    assert_eq!(exp_to_int64(ExpAny::Float64(42.9)).unwrap(), 42);
    assert_eq!(exp_to_int64(ExpAny::Int64(7)).unwrap(), 7);
    assert_eq!(exp_to_int64(ExpAny::Int(8)).unwrap(), 8);
    assert_eq!(exp_to_int64(ExpAny::Uint64(9)).unwrap(), 9);
    assert_eq!(exp_to_int64(ExpAny::Uint(10)).unwrap(), 10);
    assert_eq!(exp_to_int64(ExpAny::JsonNumber("11".into())).unwrap(), 11);
    assert_eq!(exp_to_int64(ExpAny::Nil).unwrap(), 0);
    let now = Timestamp::now().timestamp();
    let test_exp_to_int64 = exp_to_int64(ExpAny::Duration(std::time::Duration::from_secs(60))).unwrap();
    assert!((now + 60..=now + 62).contains(&test_exp_to_int64), "{test_exp_to_int64} vs {now}");
}

#[test]
fn exp_to_int64_rejects_bad_input() {
    assert!(exp_to_int64(ExpAny::String("abc".into())).is_err());
    assert!(exp_to_int64(ExpAny::JsonNumber("1.5".into())).is_err());
    assert!(exp_to_int64(ExpAny::Other).is_err());
    for negative in [
        ExpAny::Int64(-1),
        ExpAny::Float64(-3.0),
        ExpAny::Uint64(u64::MAX),
        ExpAny::String("-5".into()),
    ] {
        let error = exp_to_int64(negative).unwrap_err();
        assert_eq!(error.to_string(), "invalid token expiry");
    }
}

#[test]
fn exp_any_from_json_value() {
    assert!(matches!(ExpAny::from(&Value::Null), ExpAny::Nil));
    assert!(matches!(ExpAny::from(&json!("12")), ExpAny::String(text) if text == "12"));
    assert!(matches!(ExpAny::from(&json!(12)), ExpAny::Float64(f) if f == 12.0));
    assert!(matches!(ExpAny::from(&json!(true)), ExpAny::Other));
    assert!(matches!(ExpAny::from(&json!([1])), ExpAny::Other));
}

/// A reader that serves a fixed byte pattern and then fails.
struct Pattern(Vec<u8>);

impl Read for Pattern {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if self.0.len() < buffer.len() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "pattern exhausted",
            ));
        }
        buffer.copy_from_slice(&self.0[..buffer.len()]);
        self.0.drain(..buffer.len());
        Ok(buffer.len())
    }
}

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
    let test_generate_access_key = generate_access_key(ACCESS_KEY_MAX_LEN as isize, None).unwrap();
    let second_access_key = generate_access_key(ACCESS_KEY_MAX_LEN as isize, None).unwrap();
    assert_eq!(test_generate_access_key.len(), 20);
    assert!(test_generate_access_key.bytes().all(|byte| ALPHA_NUMERIC_TABLE.as_bytes().contains(&byte)));
    assert_ne!(test_generate_access_key, second_access_key);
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
    let credentials = create_credentials("abc", "12345678").unwrap();
    assert_eq!(
        (credentials.access_key.as_str(), credentials.secret_key.as_str(), credentials.status.as_str()),
        ("abc", "12345678", "on")
    );
    assert_eq!(credentials.expiration, time_sentinel());
    let error = create_credentials("ab", "12345678").unwrap_err();
    assert_eq!(error.to_string(), "access key length should be between 3 and 20");
    let error = create_credentials("abc", "1234567").unwrap_err();
    assert_eq!(error.to_string(), "secret key length should be between 8 and 40");
}

#[test]
fn get_new_credentials_are_valid_and_never_expire() {
    let new_credentials = get_new_credentials().unwrap();
    assert!(new_credentials.is_valid() && !new_credentials.is_expired() && !new_credentials.is_temp());
    assert_eq!((new_credentials.access_key.len(), new_credentials.secret_key.len()), (20, 40));
    assert_eq!(new_credentials.session_token, "");
    assert_eq!(new_credentials.status, "on");
}

#[test]
fn metadata_credentials_without_token_secret() {
    let mut claims = serde_json::Map::new();
    let new_credentials_with_metadata = create_new_credentials_with_metadata("AKEY", "secretkey", &mut claims, "").unwrap();
    assert_eq!(new_credentials_with_metadata.expiration, time_sentinel());
    assert_eq!(new_credentials_with_metadata.session_token, "");
    assert!(claims.is_empty(), "no claims are added without a token secret");
}

#[test]
fn metadata_credentials_enforce_the_maximum_lengths_too() {
    let mut claims = serde_json::Map::new();
    let error = create_new_credentials_with_metadata(&"a".repeat(21), "secretkey", &mut claims, "").unwrap_err();
    assert_eq!(error.to_string(), "access key length should be between 3 and 20");
    let error = create_new_credentials_with_metadata("AKEY", &"s".repeat(41), &mut claims, "").unwrap_err();
    assert_eq!(error.to_string(), "secret key length should be between 8 and 40");
    let error = create_new_credentials_with_metadata("AK", "secretkey", &mut claims, "").unwrap_err();
    assert!(error.to_string().contains("between 3 and 20"));
    let error = create_new_credentials_with_metadata("AKEY", "short", &mut claims, "").unwrap_err();
    assert!(error.to_string().contains("between 8 and 40"));
}

#[test]
fn metadata_credentials_with_token_secret_carry_a_session_token() {
    let exp = Timestamp::now().timestamp() + 600;
    let mut claims_map = serde_json::Map::new();
    claims_map.insert("exp".into(), json!(exp));
    claims_map.insert("parent".into(), json!("root"));
    let new_credentials_with_metadata = create_new_credentials_with_metadata("AKEY", "secretkey", &mut claims_map, "token-secret").unwrap();
    assert_eq!(new_credentials_with_metadata.expiration.timestamp(), exp);
    assert_eq!(
        claims_map["accessKey"], "AKEY",
        "the access key claim is written back into the metadata"
    );
    assert!(new_credentials_with_metadata.is_temp() && new_credentials_with_metadata.is_valid());
    let claims = extract_claims(&new_credentials_with_metadata.session_token, "token-secret").unwrap();
    assert_eq!(claims.access_key, "AKEY");
    assert_eq!(claims.map_claims["parent"], "root");
    assert_eq!(claims.map_claims["exp"], exp);
}

#[test]
fn metadata_credentials_with_token_secret_require_a_usable_expiry() {
    let mut claims = serde_json::Map::new();
    claims.insert("exp".into(), json!("not-a-number"));
    assert!(create_new_credentials_with_metadata("AKEY", "secretkey", &mut claims, "s").is_err());
    let mut claims = serde_json::Map::new();
    claims.insert("exp".into(), json!(-1));
    assert!(create_new_credentials_with_metadata("AKEY", "secretkey", &mut claims, "s").is_err());
    let mut claims = serde_json::Map::new();
    claims.insert("exp".into(), json!(true));
    assert!(create_new_credentials_with_metadata("AKEY", "secretkey", &mut claims, "s").is_err());
}

#[test]
fn metadata_credentials_without_exp_expire_at_the_zero_unix_time() {
    let mut claims = serde_json::Map::new();
    let new_credentials_with_metadata = create_new_credentials_with_metadata("AKEY", "secretkey", &mut claims, "s").unwrap();
    assert_eq!(new_credentials_with_metadata.expiration.timestamp(), 0);
    assert!(!new_credentials_with_metadata.session_token.is_empty());
}

#[test]
fn an_expiry_beyond_the_calendar_is_an_error_not_a_panic() {
    let mut claims = serde_json::Map::new();
    claims.insert("exp".into(), json!(i64::MAX));
    let caught = s3lite_testkit::catch_panic(|| create_new_credentials_with_metadata("AKEY", "secretkey", &mut claims, "s"));
    let error = caught.expect("must not panic").unwrap_err();
    assert_eq!(error.to_string(), "invalid token expiry");
}

#[test]
fn get_new_credentials_with_metadata_generates_keys_and_a_token() {
    let mut claims = serde_json::Map::new();
    claims.insert("exp".into(), json!(Timestamp::now().timestamp() + 60));
    let new_credentials_with_metadata = get_new_credentials_with_metadata(&mut claims, "secret").unwrap();
    assert_eq!((new_credentials_with_metadata.access_key.len(), new_credentials_with_metadata.secret_key.len()), (20, 40));
    assert_eq!(extract_claims(&new_credentials_with_metadata.session_token, "secret").unwrap().access_key, new_credentials_with_metadata.access_key);
}
