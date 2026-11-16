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
        AccessKey: "AKEY".into(),
        SecretKey: "secretkey".into(),
        ..Default::default()
    }
}

#[test]
fn constants_pin_the_documented_limits() {
    assert_eq!((accessKeyMinLen, accessKeyMaxLen), (3, 20));
    assert_eq!((secretKeyMinLen, secretKeyMaxLen), (8, 40));
    assert_eq!(alphaNumericTable.len(), 36);
    assert_eq!(alphaNumericTableLen, 36);
    assert_eq!(reservedChars, "=,");
    assert_eq!((AccountOn, AccountOff), ("on", "off"));
    assert_eq!(iamPolicyClaimNameSA, "sa-policy");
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
    assert!(!IsAccessKeyValid("ab"));
    assert!(IsAccessKeyValid("abc"));
    assert!(IsAccessKeyValid(&"x".repeat(64)), "no maximum is enforced");
    assert!(!IsSecretKeyValid("1234567"));
    assert!(IsSecretKeyValid("12345678"));
}

#[test]
fn reserved_characters_are_equals_and_comma() {
    assert!(ContainsReservedChars("a=b"));
    assert!(ContainsReservedChars("a,b"));
    assert!(!ContainsReservedChars("plain-key_1"));
    assert!(!ContainsReservedChars(""));
}

#[test]
fn anonymous_and_default_credentials() {
    let anon = AnonymousCredentials();
    assert_eq!((anon.AccessKey.as_str(), anon.SecretKey.as_str()), ("", ""));
    assert!(!anon.IsValid());
    let def = DefaultCredentials();
    assert_eq!(
        (def.AccessKey.as_str(), def.SecretKey.as_str()),
        (DefaultAccessKey, DefaultSecretKey)
    );
    assert!(def.IsValid());
    assert_eq!(DefaultAccessKey, "minioadmin");
}

#[test]
fn zero_time_is_year_one_and_sentinel_is_the_epoch() {
    assert_eq!(zeroTime().timestamp(), -62135596800);
    assert_eq!(timeSentinel().timestamp(), 0);
    assert_eq!(Credentials::default().Expiration, zeroTime());
}

#[test]
fn string_joins_keys_token_and_expiry() {
    let mut c = valid_creds();
    assert_eq!(c.String(), "AKEY:secretkey");
    c.SessionToken = "tok".into();
    assert_eq!(c.String(), "AKEY:secretkey\ntok");
    c.Expiration = Timestamp::from_unix(1_700_000_000, 0).unwrap();
    assert_eq!(c.to_string(), format!("AKEY:secretkey\ntok\n{}", c.Expiration));
    assert!(c.to_string().ends_with("2023-11-14 22:13:20 UTC"));
    c.Expiration = timeSentinel();
    assert_eq!(c.String(), "AKEY:secretkey\ntok", "the sentinel expiry is not printed");
}

#[test]
fn expiry_semantics() {
    let mut c = valid_creds();
    assert!(!c.IsExpired() && !c.IsTemp(), "zero expiry never expires");
    c.Expiration = timeSentinel();
    assert!(!c.IsExpired(), "sentinel expiry never expires");
    c.Expiration = past();
    assert!(c.IsExpired());
    c.Expiration = future();
    assert!(!c.IsExpired());
}

#[test]
fn temporary_needs_token_and_real_expiry() {
    let mut c = valid_creds();
    c.SessionToken = "tok".into();
    assert!(!c.IsTemp(), "no expiry");
    c.Expiration = timeSentinel();
    assert!(!c.IsTemp(), "sentinel expiry");
    c.Expiration = future();
    assert!(c.IsTemp());
    c.SessionToken.clear();
    assert!(!c.IsTemp(), "no token");
}

#[test]
fn service_account_and_implied_policy() {
    let mut c = valid_creds();
    assert!(!c.IsServiceAccount() && !c.IsImpliedPolicy());
    c.Claims.insert("sa-policy".into(), json!("inherited-policy"));
    assert!(!c.IsServiceAccount(), "a parent user is required");
    c.ParentUser = "root".into();
    assert!(c.IsServiceAccount() && c.IsImpliedPolicy());
    c.Claims.insert("sa-policy".into(), json!("embedded-policy"));
    assert!(c.IsServiceAccount() && !c.IsImpliedPolicy());
}

#[test]
fn validity_checks_status_lengths_and_expiry() {
    let mut c = valid_creds();
    assert!(c.IsValid());
    c.Status = AccountOff.into();
    assert!(!c.IsValid());
    c.Status = AccountOn.into();
    assert!(c.IsValid());
    c.AccessKey = "ab".into();
    assert!(!c.IsValid());
    c.AccessKey = "AKEY".into();
    c.SecretKey = "short".into();
    assert!(!c.IsValid());
    c.SecretKey = "secretkey".into();
    c.Expiration = past();
    assert!(!c.IsValid());
}

#[test]
fn equal_compares_keys_and_tokens_and_requires_a_valid_argument() {
    let a = valid_creds();
    assert!(a.Equal(&valid_creds()));
    let mut b = valid_creds();
    b.SecretKey = "secretkeY".into();
    assert!(!a.Equal(&b), "same length, different secret");
    b.SecretKey = "secretkey-longer".into();
    assert!(!a.Equal(&b), "different length");
    let mut c = valid_creds();
    c.AccessKey = "OTHER".into();
    assert!(!a.Equal(&c));
    let mut d = valid_creds();
    d.SessionToken = "tok".into();
    assert!(!a.Equal(&d), "token differs");
    let mut off = valid_creds();
    off.Status = AccountOff.into();
    assert!(!a.Equal(&off), "an invalid argument is never equal");
}

#[test]
fn json_uses_the_frozen_wire_names_and_omits_empty_values() {
    let mut c = valid_creds();
    c.Expiration = Timestamp::from_unix(1_700_000_000, 0).unwrap();
    c.Status = "on".into();
    c.Groups = vec!["g1".into()];
    c.Claims.insert("k".into(), json!(1));
    let v: Value = serde_json::to_value(&c).unwrap();
    assert_eq!(v["accessKey"], "AKEY");
    assert_eq!(v["secretKey"], "secretkey");
    assert_eq!(v["sessionToken"], "");
    assert_eq!(v["status"], "on");
    assert_eq!(v["groups"], json!(["g1"]));
    assert_eq!(v["claims"], json!({"k": 1}));
    for absent in ["parentUser", "name", "description", "comment"] {
        assert!(v.get(absent).is_none(), "{absent} must be omitted");
    }
    let back: Credentials = serde_json::from_value(v).unwrap();
    assert_eq!(back.Expiration, c.Expiration);
    assert_eq!(back.Groups, c.Groups);
    assert_eq!(back.Claims, c.Claims);
}

#[test]
fn json_defaults_missing_fields() {
    let c: Credentials = serde_json::from_str(r#"{"accessKey":"A","secretKey":"S"}"#).unwrap();
    assert_eq!((c.AccessKey.as_str(), c.SecretKey.as_str()), ("A", "S"));
    assert_eq!(c.Expiration, zeroTime());
    assert!(c.Claims.is_empty() && c.Groups.is_empty());
}

#[test]
fn exp_to_int64_converts_every_spelling() {
    assert_eq!(ExpToInt64(ExpAny::String("42".into())).unwrap(), 42);
    assert_eq!(ExpToInt64(ExpAny::Float64(42.9)).unwrap(), 42);
    assert_eq!(ExpToInt64(ExpAny::Int64(7)).unwrap(), 7);
    assert_eq!(ExpToInt64(ExpAny::Int(8)).unwrap(), 8);
    assert_eq!(ExpToInt64(ExpAny::Uint64(9)).unwrap(), 9);
    assert_eq!(ExpToInt64(ExpAny::Uint(10)).unwrap(), 10);
    assert_eq!(ExpToInt64(ExpAny::JsonNumber("11".into())).unwrap(), 11);
    assert_eq!(ExpToInt64(ExpAny::Nil).unwrap(), 0);
    let now = Timestamp::now().timestamp();
    let d = ExpToInt64(ExpAny::Duration(std::time::Duration::from_secs(60))).unwrap();
    assert!((now + 60..=now + 62).contains(&d), "{d} vs {now}");
}

#[test]
fn exp_to_int64_rejects_bad_input() {
    assert!(ExpToInt64(ExpAny::String("abc".into())).is_err());
    assert!(ExpToInt64(ExpAny::JsonNumber("1.5".into())).is_err());
    assert!(ExpToInt64(ExpAny::Other).is_err());
    for negative in [
        ExpAny::Int64(-1),
        ExpAny::Float64(-3.0),
        ExpAny::Uint64(u64::MAX),
        ExpAny::String("-5".into()),
    ] {
        let e = ExpToInt64(negative).unwrap_err();
        assert_eq!(e.to_string(), "invalid token expiry");
    }
}

#[test]
fn exp_any_from_json_value() {
    assert!(matches!(ExpAny::from(&Value::Null), ExpAny::Nil));
    assert!(matches!(ExpAny::from(&json!("12")), ExpAny::String(s) if s == "12"));
    assert!(matches!(ExpAny::from(&json!(12)), ExpAny::Float64(f) if f == 12.0));
    assert!(matches!(ExpAny::from(&json!(true)), ExpAny::Other));
    assert!(matches!(ExpAny::from(&json!([1])), ExpAny::Other));
}

/// A reader that serves a fixed byte pattern and then fails.
struct Pattern(Vec<u8>);

impl Read for Pattern {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.0.len() < buf.len() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "pattern exhausted",
            ));
        }
        buf.copy_from_slice(&self.0[..buf.len()]);
        self.0.drain(..buf.len());
        Ok(buf.len())
    }
}

#[test]
fn access_key_maps_random_bytes_onto_the_table() {
    let mut src = Pattern((0u8..=255).cycle().take(40).collect());
    let key = GenerateAccessKey(20, Some(&mut src)).unwrap();
    assert_eq!(key, "0123456789ABCDEFGHIJ");
    let mut src = Pattern(vec![36, 37, 71, 72]);
    assert_eq!(GenerateAccessKey(4, Some(&mut src)).unwrap(), "01Z0");
}

#[test]
fn access_key_defaults_to_the_maximum_length() {
    let mut src = Pattern(vec![0; 20]);
    assert_eq!(GenerateAccessKey(0, Some(&mut src)).unwrap(), "0".repeat(20));
    let mut src = Pattern(vec![1; 20]);
    assert_eq!(GenerateAccessKey(-5, Some(&mut src)).unwrap(), "1".repeat(20));
}

#[test]
fn access_key_rejects_short_lengths_and_failing_readers() {
    let e = GenerateAccessKey(2, None).unwrap_err();
    assert_eq!(e.to_string(), "auth: access key length is too short");
    let mut src = Pattern(vec![0; 3]);
    let e = GenerateAccessKey(5, Some(&mut src)).unwrap_err();
    assert_eq!(e.to_string(), "pattern exhausted");
}

#[test]
fn random_access_keys_are_alphanumeric_and_distinct() {
    let a = GenerateAccessKey(accessKeyMaxLen as isize, None).unwrap();
    let b = GenerateAccessKey(accessKeyMaxLen as isize, None).unwrap();
    assert_eq!(a.len(), 20);
    assert!(a.bytes().all(|c| alphaNumericTable.as_bytes().contains(&c)));
    assert_ne!(a, b);
}

#[test]
fn secret_key_is_unpadded_base64_with_slash_replaced() {
    let mut src = Pattern(vec![0xff; 30]);
    let key = GenerateSecretKey(40, Some(&mut src)).unwrap();
    assert_eq!(key.len(), 40);
    assert_eq!(key, "+".repeat(40), "0xff bytes encode to '/' which becomes '+'");
    let mut src = Pattern(vec![0; 6]);
    assert_eq!(GenerateSecretKey(8, Some(&mut src)).unwrap(), "A".repeat(8));
}

#[test]
fn secret_key_defaults_and_errors() {
    let mut src = Pattern(vec![0; 30]);
    assert_eq!(GenerateSecretKey(0, Some(&mut src)).unwrap().len(), 40);
    let mut src = Pattern(vec![0; 30]);
    assert_eq!(GenerateSecretKey(-1, Some(&mut src)).unwrap().len(), 40);
    let e = GenerateSecretKey(7, None).unwrap_err();
    assert_eq!(e.to_string(), "auth: secret key length is too short");
    let mut src = Pattern(vec![0; 2]);
    assert!(GenerateSecretKey(8, Some(&mut src)).is_err());
    let random = GenerateSecretKey(40, None).unwrap();
    assert_eq!(random.len(), 40);
    assert!(!random.contains('/'));
}

#[test]
fn generate_credentials_returns_max_length_keys() {
    let (ak, sk) = GenerateCredentials().unwrap();
    assert_eq!((ak.len(), sk.len()), (20, 40));
    assert!(IsAccessKeyValid(&ak) && IsSecretKeyValid(&sk));
}

#[test]
fn create_credentials_validates_lengths() {
    let c = CreateCredentials("abc", "12345678").unwrap();
    assert_eq!(
        (c.AccessKey.as_str(), c.SecretKey.as_str(), c.Status.as_str()),
        ("abc", "12345678", "on")
    );
    assert_eq!(c.Expiration, timeSentinel());
    let e = CreateCredentials("ab", "12345678").unwrap_err();
    assert_eq!(e.to_string(), "access key length should be between 3 and 20");
    let e = CreateCredentials("abc", "1234567").unwrap_err();
    assert_eq!(e.to_string(), "secret key length should be between 8 and 40");
}

#[test]
fn get_new_credentials_are_valid_and_never_expire() {
    let c = GetNewCredentials().unwrap();
    assert!(c.IsValid() && !c.IsExpired() && !c.IsTemp());
    assert_eq!((c.AccessKey.len(), c.SecretKey.len()), (20, 40));
    assert_eq!(c.SessionToken, "");
    assert_eq!(c.Status, "on");
}

#[test]
fn metadata_credentials_without_token_secret() {
    let mut m = serde_json::Map::new();
    let c = CreateNewCredentialsWithMetadata("AKEY", "secretkey", &mut m, "").unwrap();
    assert_eq!(c.Expiration, timeSentinel());
    assert_eq!(c.SessionToken, "");
    assert!(m.is_empty(), "no claims are added without a token secret");
}

#[test]
fn metadata_credentials_enforce_the_maximum_lengths_too() {
    let mut m = serde_json::Map::new();
    let e = CreateNewCredentialsWithMetadata(&"a".repeat(21), "secretkey", &mut m, "").unwrap_err();
    assert_eq!(e.to_string(), "access key length should be between 3 and 20");
    let e = CreateNewCredentialsWithMetadata("AKEY", &"s".repeat(41), &mut m, "").unwrap_err();
    assert_eq!(e.to_string(), "secret key length should be between 8 and 40");
    let e = CreateNewCredentialsWithMetadata("AK", "secretkey", &mut m, "").unwrap_err();
    assert!(e.to_string().contains("between 3 and 20"));
    let e = CreateNewCredentialsWithMetadata("AKEY", "short", &mut m, "").unwrap_err();
    assert!(e.to_string().contains("between 8 and 40"));
}

#[test]
fn metadata_credentials_with_token_secret_carry_a_session_token() {
    let exp = Timestamp::now().timestamp() + 600;
    let mut m = serde_json::Map::new();
    m.insert("exp".into(), json!(exp));
    m.insert("parent".into(), json!("root"));
    let c = CreateNewCredentialsWithMetadata("AKEY", "secretkey", &mut m, "token-secret").unwrap();
    assert_eq!(c.Expiration.timestamp(), exp);
    assert_eq!(
        m["accessKey"], "AKEY",
        "the access key claim is written back into the metadata"
    );
    assert!(c.IsTemp() && c.IsValid());
    let claims = ExtractClaims(&c.SessionToken, "token-secret").unwrap();
    assert_eq!(claims.AccessKey, "AKEY");
    assert_eq!(claims.MapClaims["parent"], "root");
    assert_eq!(claims.MapClaims["exp"], exp);
}

#[test]
fn metadata_credentials_with_token_secret_require_a_usable_expiry() {
    let mut m = serde_json::Map::new();
    m.insert("exp".into(), json!("not-a-number"));
    assert!(CreateNewCredentialsWithMetadata("AKEY", "secretkey", &mut m, "s").is_err());
    let mut m = serde_json::Map::new();
    m.insert("exp".into(), json!(-1));
    assert!(CreateNewCredentialsWithMetadata("AKEY", "secretkey", &mut m, "s").is_err());
    let mut m = serde_json::Map::new();
    m.insert("exp".into(), json!(true));
    assert!(CreateNewCredentialsWithMetadata("AKEY", "secretkey", &mut m, "s").is_err());
}

#[test]
fn metadata_credentials_without_exp_expire_at_the_zero_unix_time() {
    let mut m = serde_json::Map::new();
    let c = CreateNewCredentialsWithMetadata("AKEY", "secretkey", &mut m, "s").unwrap();
    assert_eq!(c.Expiration.timestamp(), 0);
    assert!(!c.SessionToken.is_empty());
}

#[test]
fn an_expiry_beyond_the_calendar_is_an_error_not_a_panic() {
    let mut m = serde_json::Map::new();
    m.insert("exp".into(), json!(i64::MAX));
    let r = s3lite_testkit::catch_panic(|| CreateNewCredentialsWithMetadata("AKEY", "secretkey", &mut m, "s"));
    let e = r.expect("must not panic").unwrap_err();
    assert_eq!(e.to_string(), "invalid token expiry");
}

#[test]
fn get_new_credentials_with_metadata_generates_keys_and_a_token() {
    let mut m = serde_json::Map::new();
    m.insert("exp".into(), json!(Timestamp::now().timestamp() + 60));
    let c = GetNewCredentialsWithMetadata(&mut m, "secret").unwrap();
    assert_eq!((c.AccessKey.len(), c.SecretKey.len()), (20, 40));
    assert_eq!(ExtractClaims(&c.SessionToken, "secret").unwrap().AccessKey, c.AccessKey);
}
