use s3lite_auth::auth::*;
use s3lite_time::Timestamp;
use serde_json::{Value, json};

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
        (default_access_key(), default_secret_key())
    );
    assert!(def.is_valid());
    assert_eq!(default_access_key(), format!("{}admin", s3lite_kernel::domain::kernel::vendor::active().name()));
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
