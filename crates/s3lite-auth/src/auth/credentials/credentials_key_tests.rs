use super::*;
use crate::auth::credentials::constants::{default_access_key, default_secret_key};
use crate::auth::credentials::ExpAny;
use std::io::{Cursor, Read};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

// A reader that fails: the only way a credential generation of the server fails at all.
struct FailingReader;

impl Read for FailingReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let _ = buffer;
        Err(std::io::Error::other("the random source is gone"))
    }
}

#[test]
fn anonymous_credentials_carry_no_identity() {
    let cred = anonymous_credentials();
    assert_eq!(cred.access_key, "", "an anonymous caller has no account to name");
    assert_eq!(cred.secret_key, "");
    assert_eq!(cred.session_token, "");
    assert_eq!(cred.expiration, zero_time(), "anonymous credentials are not a session, so they have no expiry to reach");
}

#[test]
fn the_reserved_characters_are_the_separators_of_the_credential_wire_format() {
    assert!(contains_reserved_chars("key=value"), "= separates the fields of a stored credential");
    assert!(contains_reserved_chars("key,value"), ", separates the credentials of a list");
    assert!(!contains_reserved_chars("s3literoot"), "an ordinary key is alphanumeric");
    assert!(!contains_reserved_chars(""), "the empty key holds no character that could be reserved");
}

#[test]
fn the_length_limits_of_access_and_secret_keys() {
    assert!(!is_access_key_valid("ab"), "the shortest access key the server accepts is three characters");
    assert!(is_access_key_valid("abc"));
    assert!(!is_secret_key_valid("1234567"), "the shortest secret key the server accepts is eight characters");
    assert!(is_secret_key_valid("12345678"));
}

#[test]
fn the_default_credentials_follow_the_vendor_profile() {
    let acme = s3lite_kernel::domain::kernel::vendor::Vendor::new("acme").unwrap();
    let cred = default_credentials_of(&acme);
    assert_eq!((cred.access_key.as_str(), cred.secret_key.as_str()), ("acmeadmin", "acmeadmin"));
}

#[test]
fn the_default_credentials_are_the_well_known_pair() {
    let cred = default_credentials();
    assert_eq!(cred.access_key, default_access_key());
    assert_eq!(cred.secret_key, default_secret_key());
    assert_eq!(cred.access_key, format!("{}admin", s3lite_kernel::domain::kernel::vendor::active().name()));
    assert_eq!(cred.status, "", "the built-in pair carries no account state of its own");
    assert_eq!(cred.expiration, zero_time(), "the built-in pair is not a session token and never expires");
}

#[test]
fn zero_time_is_the_reference_zero_time_and_the_sentinel_is_the_epoch() {
    assert_eq!(zero_time().0, chrono::DateTime::<chrono::Utc>::UNIX_EPOCH - chrono::TimeDelta::seconds(62_135_596_800), "the zero time value is year one, not the epoch");
    assert_eq!(time_sentinel().0, chrono::DateTime::<chrono::Utc>::UNIX_EPOCH, "Unix second zero in UTC is the epoch, and it means a credential with no expiry at all");
    assert_eq!(default_expiration(), zero_time(), "a credential read without an expiry field is the zero time");
    assert!(is_zero(&zero_time()));
    assert!(!is_zero(&time_sentinel()), "the sentinel is a real instant, which is why it is not zero");
}

#[test]
fn an_expiry_written_as_text_becomes_the_number_of_seconds_it_names() {
    assert_eq!(exp_to_int64(ExpAny::String("1700000000".to_string())).unwrap(), 1_700_000_000);
    assert_eq!(exp_to_int64(ExpAny::JsonNumber("1700000000".to_string())).unwrap(), 1_700_000_000);
}

#[test]
fn an_expiry_that_is_not_a_number_is_refused() {
    assert!(exp_to_int64(ExpAny::String("tomorrow".to_string())).is_err(), "a token that names no instant must not be read as one");
    assert!(exp_to_int64(ExpAny::JsonNumber("1e999".to_string())).is_err(), "a number outside i64 is not an instant either");
    assert!(exp_to_int64(ExpAny::Other).is_err(), "a bool or an object where the expiry belongs is not an expiry");
}

#[test]
fn an_expiry_before_the_epoch_is_refused() {
    assert_eq!(exp_to_int64(ExpAny::Nil).unwrap(), 0, "a token without an expiry is read as no expiry, not as a refusal");
    assert!(exp_to_int64(ExpAny::Int64(-1)).is_err(), "a negative expiry is not an instant the server can compare against");
    assert!(exp_to_int64(ExpAny::String("-5".to_string())).is_err(), "the same when it arrives as text");
}

#[test]
fn every_other_numeric_form_of_the_expiry_keeps_whole_seconds() {
    assert_eq!(exp_to_int64(ExpAny::Float64(1_700_000_000.9)).unwrap(), 1_700_000_000, "the fraction of a second is dropped, as in the reference");
    assert_eq!(exp_to_int64(ExpAny::Int64(1_700_000_000)).unwrap(), 1_700_000_000);
    assert_eq!(exp_to_int64(ExpAny::Int(7)).unwrap(), 7);
    assert_eq!(exp_to_int64(ExpAny::Uint64(9)).unwrap(), 9);
    assert_eq!(exp_to_int64(ExpAny::Uint(11)).unwrap(), 11);
}

#[test]
fn an_expiry_given_as_a_duration_is_counted_from_now() {
    let now = chrono::Utc::now().timestamp();
    let expiry = exp_to_int64(ExpAny::Duration(Duration::from_secs(3_600))).unwrap();
    assert!((now + 3_600 - expiry).abs() <= 1, "a duration expiry is the instant one hour from this moment, got {expiry} against {now}");
}

#[test]
fn generated_credentials_are_the_maximum_lengths_of_their_kinds() {
    let (access_key, secret_key) = generate_credentials();
    assert_eq!(access_key.len(), ACCESS_KEY_MAX_LEN);
    assert_eq!(secret_key.len(), SECRET_KEY_MAX_LEN);
    assert!(access_key.chars().all(|c| ALPHA_NUMERIC_TABLE.contains(c)), "an access key is drawn from the alphanumeric table, got {access_key}");
}

#[test]
fn generated_credentials_are_fresh_and_made_of_the_characters_of_their_kinds() {
    let (access_key, secret_key) = generate_credentials();
    assert!(secret_key.chars().all(|c| c.is_ascii_alphanumeric() || c == '+'), "a secret key is unpadded base64 without the slash, got {secret_key}");
    assert!(is_access_key_valid(&access_key) && is_secret_key_valid(&secret_key));
    assert_ne!((access_key, secret_key), generate_credentials(), "two generated pairs must not be the same pair");
}

#[test]
fn a_secret_key_has_no_slash_where_the_base64_of_its_bytes_has_one() {
    assert_eq!(secret_key_from_bytes(&[0xff, 0xff, 0xff]), "++++", "the slash of the base64 alphabet is written as a plus");
    assert_eq!(secret_key_from_bytes(&[0x00, 0x10, 0x83]), "ABCD");
}

#[test]
fn the_same_random_bytes_always_give_the_same_keys() {
    let bytes = vec![7u8; ACCESS_KEY_MAX_LEN + SECRET_KEY_MAX_LEN * 6 / 8];
    let (access_key, secret_key) = generate_credentials_from(&mut Cursor::new(bytes.clone())).unwrap();
    assert_eq!(access_key, "7".repeat(ACCESS_KEY_MAX_LEN), "every random byte 7 selects the same character of the alphanumeric table");
    assert_eq!(secret_key.len(), SECRET_KEY_MAX_LEN, "the secret key is the base64 of 30 bytes, which is 40 characters");
    let again = generate_credentials_from(&mut Cursor::new(bytes)).unwrap();
    assert_eq!((access_key, secret_key), again, "the reader, not the clock, decides the key");
}

#[test]
fn a_random_source_that_fails_gives_no_credentials() {
    assert!(generate_credentials_from(&mut FailingReader).is_err(), "a key of unknown randomness must never be handed out");
    assert!(generate_access_key(ACCESS_KEY_MIN_LEN as isize, Some(&mut FailingReader)).is_err());
    assert!(generate_secret_key(SECRET_KEY_MIN_LEN as isize, Some(&mut FailingReader)).is_err());
}

#[test]
fn an_access_key_length_below_the_minimum_is_refused_and_zero_means_the_maximum() {
    assert!(generate_access_key(2, None).is_err(), "two characters is not an access key");
    assert_eq!(generate_access_key(0, None).unwrap().len(), ACCESS_KEY_MAX_LEN, "a length of zero asks for the automatic length");
    assert_eq!(generate_access_key(-1, None).unwrap().len(), ACCESS_KEY_MAX_LEN, "a negative length is the same automatic request");
    assert_eq!(generate_access_key(ACCESS_KEY_MIN_LEN as isize, None).unwrap().len(), ACCESS_KEY_MIN_LEN);
}

#[test]
fn a_secret_key_length_below_the_minimum_is_refused_and_zero_means_the_maximum() {
    assert!(generate_secret_key(7, None).is_err(), "seven characters is not a secret key");
    assert_eq!(generate_secret_key(0, None).unwrap().len(), SECRET_KEY_MAX_LEN, "a length of zero asks for the automatic length");
    assert_eq!(generate_secret_key(-3, None).unwrap().len(), SECRET_KEY_MAX_LEN);
}

#[test]
fn a_secret_key_never_carries_the_url_separator() {
    let secret = generate_secret_key(SECRET_KEY_MAX_LEN as isize, Some(&mut Cursor::new(vec![0xffu8; SECRET_KEY_MAX_LEN * 6 / 8]))).unwrap();
    assert_eq!(secret, "+".repeat(SECRET_KEY_MAX_LEN), "base64 / is replaced by + so the key survives a URL path: {secret}");
}

#[test]
fn credentials_of_given_keys_are_refused_when_a_key_is_out_of_range() {
    let mut claims = serde_json::Map::new();
    assert!(create_new_credentials_with_metadata("ab", "12345678", &mut claims, "").is_err(), "an access key below three characters");
    assert!(create_new_credentials_with_metadata(&"a".repeat(21), "12345678", &mut claims, "").is_err(), "an access key above twenty characters");
    assert!(create_new_credentials_with_metadata("s3literoot", "1234567", &mut claims, "").is_err(), "a secret key below eight characters");
    assert!(create_new_credentials_with_metadata("s3literoot", &"s".repeat(41), &mut claims, "").is_err(), "a secret key above forty characters");
}

#[test]
fn without_a_token_secret_no_session_token_is_signed() {
    let mut claims = serde_json::Map::new();
    let cred = create_new_credentials_with_metadata("s3literoot", "s3literoot", &mut claims, "").unwrap();
    assert_eq!(cred.status, ACCOUNT_ON, "a credential created for an account is enabled");
    assert_eq!(cred.expiration, time_sentinel(), "with no token secret there is no session, and the sentinel is how that is stored");
    assert_eq!(cred.session_token, "", "nothing was signed, so there is nothing to send");
}

#[test]
fn a_token_secret_signs_a_session_token_at_the_expiry_the_claims_name() {
    let mut claims = serde_json::Map::new();
    claims.insert("exp".to_string(), serde_json::Value::from(2_000_000_000i64));
    let cred = create_new_credentials_with_metadata("s3literoot", "s3literoot", &mut claims, "temp-secret").unwrap();
    assert_eq!(cred.expiration.0, chrono::DateTime::<chrono::Utc>::from_timestamp(2_000_000_000, 0).unwrap(), "the expiry of the credential is the instant the token claims");
    assert_eq!(cred.session_token.split('.').count(), 3, "a session token is the three parts of a JWT");
}

#[test]
fn an_expiry_beyond_the_calendar_range_is_refused() {
    let mut claims = serde_json::Map::new();
    claims.insert("exp".to_string(), serde_json::Value::from(i64::MAX));
    let error = create_new_credentials_with_metadata("s3literoot", "s3literoot", &mut claims, "temp-secret").unwrap_err();
    assert_eq!(error.to_string(), "invalid token expiry", "the Unix time conversion would wrap here, so the token is refused instead");
}

#[test]
fn a_token_signed_for_an_access_key_carries_it_and_the_claims_in_sorted_order() {
    let mut claims = serde_json::Map::new();
    claims.insert("zeta".to_string(), serde_json::Value::from(1));
    claims.insert("alpha".to_string(), serde_json::Value::from(2));
    let token = jwt_sign_with_access_key("s3literoot", &mut claims, "temp-secret");
    let parts: Vec<&str> = token.split('.').collect();
    assert_eq!(parts.len(), 3);
    use base64::Engine;
    let enc = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let header = String::from_utf8(enc.decode(parts[0]).unwrap()).unwrap();
    assert_eq!(header, r#"{"alg":"HS512","typ":"JWT"}"#, "the session token of a batch submitter is always HS512");
    let payload = String::from_utf8(enc.decode(parts[1]).unwrap()).unwrap();
    assert_eq!(payload, r#"{"accessKey":"s3literoot","alpha":2,"zeta":1}"#, "the claims are marshalled with the keys sorted, and the access key is put in for the caller");
}

#[test]
fn the_characters_reference_escapes_in_json_stay_escaped_in_the_token() {
    let mut claims = serde_json::Map::new();
    claims.insert("policy".to_string(), serde_json::Value::from("<a>&"));
    let token = jwt_sign_with_access_key("s3literoot", &mut claims, "temp-secret");
    let payload = String::from_utf8(base64::Engine::decode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, token.split('.').nth(1).unwrap()).unwrap()).unwrap();
    assert!(payload.contains(r#""policy":"\u003ca\u003e\u0026""#), "the JSON encoding escapes <, > and & into \\u00XX sequences, and the token must byte-match what the reference server signs: {payload}");
}

#[test]
fn the_same_claims_and_secret_always_sign_the_same_token() {
    let sign = || {
        let mut claims = serde_json::Map::new();
        claims.insert("exp".to_string(), serde_json::Value::from(2_000_000_000i64));
        jwt_sign_with_access_key("s3literoot", &mut claims, "temp-secret")
    };
    assert_eq!(sign(), sign(), "a session token is a function of its claims and secret, never of the clock");
}

#[test]
fn credentials_read_from_the_random_source_carry_a_signed_session_token() {
    let mut claims = serde_json::Map::new();
    claims.insert("exp".to_string(), serde_json::Value::from(2_000_000_000i64));
    let cred = get_new_credentials_with_metadata_from(&mut Cursor::new(vec![3u8; 100]), &mut claims, "temp-secret").unwrap();
    assert_eq!(cred.access_key.len(), ACCESS_KEY_MAX_LEN);
    assert_eq!(cred.secret_key.len(), SECRET_KEY_MAX_LEN);
    assert_eq!(cred.expiration.0, chrono::DateTime::<chrono::Utc>::from_timestamp(2_000_000_000, 0).unwrap());
    assert!(!cred.session_token.is_empty(), "a token secret was given, so the credential is a session");
}

#[test]
fn the_expiry_of_a_new_credential_is_read_from_the_claims_of_the_request() {
    let mut claims = serde_json::Map::new();
    let cred = get_new_credentials_with_metadata(&mut claims, "temp-secret").unwrap();
    assert_eq!(cred.expiration, time_sentinel(), "no exp claim means no expiry, which is stored as the epoch sentinel");
    assert!(SystemTime::now().duration_since(UNIX_EPOCH).is_ok());
}

// A reader that answers the first read and fails on the next one: the access key is drawn, the secret key is not.
struct PartReader {
    left: usize,
}

impl Read for PartReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if self.left == 0 {
            return Err(std::io::Error::other("the random source ran out"));
        }
        let take = self.left.min(buffer.len());
        for byte in buffer[..take].iter_mut() {
            *byte = 7;
        }
        self.left -= take;
        Ok(take)
    }
}

#[test]
fn a_random_source_that_runs_out_between_the_two_keys_refuses_the_pair() {
    let error = generate_credentials_from(&mut PartReader { left: ACCESS_KEY_MAX_LEN }).unwrap_err();
    assert_eq!(error.to_string(), "the random source ran out", "the access key was drawn but the secret key was not, so no half credential is returned");
}

#[test]
fn a_session_whose_keys_cannot_be_drawn_is_never_created() {
    let mut claims = serde_json::Map::new();
    claims.insert("exp".to_string(), serde_json::Value::from(2_000_000_000i64));
    let error = get_new_credentials_with_metadata_from(&mut FailingReader, &mut claims, "temp-secret").unwrap_err();
    assert_eq!(error.to_string(), "the random source is gone", "the failure of the random source is reported as it is, before any token is signed");
}

#[test]
fn an_expiry_claim_that_is_not_a_number_refuses_the_session() {
    let mut claims = serde_json::Map::new();
    claims.insert("exp".to_string(), serde_json::Value::Bool(true));
    let error = create_new_credentials_with_metadata("s3literoot", "s3literoot", &mut claims, "temp-secret").unwrap_err();
    assert_eq!(error.to_string(), "invalid token expiry", "a true/false expiry is no instant at all, unlike one beyond the calendar range");
}
