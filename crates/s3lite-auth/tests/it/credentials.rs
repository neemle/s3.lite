//! `auth::Credentials`, key validation and generation.
use s3lite_auth::auth::{
    ACCESS_KEY_MAX_LEN, ACCESS_KEY_MIN_LEN, ACCOUNT_OFF, ACCOUNT_ON, ALPHA_NUMERIC_TABLE,
    ALPHA_NUMERIC_TABLE_LEN, CredentialError, Credentials, DEFAULT_ACCESS_KEY, DEFAULT_SECRET_KEY,
    ExpAny, IAM_POLICY_CLAIM_NAME_SA, RESERVED_CHARS, SECRET_KEY_MAX_LEN, SECRET_KEY_MIN_LEN,
    anonymous_credentials, contains_reserved_chars, create_credentials,
    create_new_credentials_with_metadata, default_credentials, exp_to_int64, extract_claims,
    generate_access_key, generate_credentials, generate_credentials_from, generate_secret_key,
    get_new_credentials_with_metadata, get_new_credentials_with_metadata_from, is_access_key_valid,
    is_secret_key_valid, time_sentinel, zero_time,
};
use base64::Engine as _;
use rand::TryRng as _;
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
    let mut creds = valid_creds();
    assert_eq!(creds.string(), "AKEY:secretkey");
    creds.session_token = "tok".into();
    assert_eq!(creds.string(), "AKEY:secretkey\ntok");
    creds.expiration = Timestamp::from_unix(1_700_000_000, 0).unwrap();
    assert_eq!(creds.to_string(), format!("AKEY:secretkey\ntok\n{}", creds.expiration));
    assert!(creds.to_string().ends_with("2023-11-14 22:13:20 UTC"));
    creds.expiration = time_sentinel();
    assert_eq!(creds.string(), "AKEY:secretkey\ntok", "the sentinel expiry is not printed");
}

#[test]
fn expiry_semantics() {
    let mut creds = valid_creds();
    assert!(!creds.is_expired() && !creds.is_temp(), "zero expiry never expires");
    creds.expiration = time_sentinel();
    assert!(!creds.is_expired(), "sentinel expiry never expires");
    creds.expiration = past();
    assert!(creds.is_expired());
    creds.expiration = future();
    assert!(!creds.is_expired());
}

#[test]
fn temporary_needs_token_and_real_expiry() {
    let mut creds = valid_creds();
    creds.session_token = "tok".into();
    assert!(!creds.is_temp(), "no expiry");
    creds.expiration = time_sentinel();
    assert!(!creds.is_temp(), "sentinel expiry");
    creds.expiration = future();
    assert!(creds.is_temp());
    creds.session_token.clear();
    assert!(!creds.is_temp(), "no token");
}

#[test]
fn service_account_and_implied_policy() {
    let mut creds = valid_creds();
    assert!(!creds.is_service_account() && !creds.is_implied_policy());
    creds.claims.insert("sa-policy".into(), json!("inherited-policy"));
    assert!(!creds.is_service_account(), "a parent user is required");
    creds.parent_user = "root".into();
    assert!(creds.is_service_account() && creds.is_implied_policy());
    creds.claims.insert("sa-policy".into(), json!("embedded-policy"));
    assert!(creds.is_service_account() && !creds.is_implied_policy());
}

#[test]
fn validity_checks_status_lengths_and_expiry() {
    let mut creds = valid_creds();
    assert!(creds.is_valid());
    creds.status = ACCOUNT_OFF.into();
    assert!(!creds.is_valid());
    creds.status = ACCOUNT_ON.into();
    assert!(creds.is_valid());
    creds.access_key = "ab".into();
    assert!(!creds.is_valid());
    creds.access_key = "AKEY".into();
    creds.secret_key = "short".into();
    assert!(!creds.is_valid());
    creds.secret_key = "secretkey".into();
    creds.expiration = past();
    assert!(!creds.is_valid());
}

#[test]
fn equal_compares_keys_and_tokens_and_requires_a_valid_argument() {
    let base = valid_creds();
    assert!(base.equal(&valid_creds()));
    let mut variant = valid_creds();
    variant.secret_key = "secretkeY".into();
    assert!(!base.equal(&variant), "same length, different secret");
    variant.secret_key = "secretkey-longer".into();
    assert!(!base.equal(&variant), "different length");
    let mut other_key = valid_creds();
    other_key.access_key = "OTHER".into();
    assert!(!base.equal(&other_key));
    let mut other_token = valid_creds();
    other_token.session_token = "tok".into();
    assert!(!base.equal(&other_token), "token differs");
    let mut off = valid_creds();
    off.status = ACCOUNT_OFF.into();
    assert!(!base.equal(&off), "an invalid argument is never equal");
}

#[test]
fn json_uses_the_frozen_wire_names_and_omits_empty_values() {
    let mut creds = valid_creds();
    creds.expiration = Timestamp::from_unix(1_700_000_000, 0).unwrap();
    creds.status = "on".into();
    creds.groups = vec!["g1".into()];
    creds.claims.insert("k".into(), json!(1));
    let value: Value = serde_json::to_value(&creds).unwrap();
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
    assert_eq!(back.expiration, creds.expiration);
    assert_eq!(back.groups, creds.groups);
    assert_eq!(back.claims, creds.claims);
}

#[test]
fn json_defaults_missing_fields() {
    let creds: Credentials = serde_json::from_str(r#"{"accessKey":"A","secretKey":"S"}"#).unwrap();
    assert_eq!((creds.access_key.as_str(), creds.secret_key.as_str()), ("A", "S"));
    assert_eq!(creds.expiration, zero_time());
    assert!(creds.claims.is_empty() && creds.groups.is_empty());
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
    let converted = exp_to_int64(ExpAny::Duration(std::time::Duration::from_secs(60))).unwrap();
    assert!((now + 60..=now + 62).contains(&converted), "{converted} vs {now}");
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
