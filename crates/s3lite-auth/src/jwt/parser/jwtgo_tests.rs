use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64
}

fn flags(error: &anyhow::Error) -> &ValidationError {
    error.downcast_ref::<ValidationError>().expect("a validation error is what the parser reports")
}

#[test]
fn a_validation_error_says_whatever_it_carries_first() {
    let with_inner = ValidationError { inner: Some("the real reason".to_string()), errors: VALIDATION_ERROR_MALFORMED, text: "token is malformed".to_string() };
    assert_eq!(with_inner.to_string(), "the real reason", "an inner error is more specific than the package text");

    let with_text = new_validation_error("Token is expired", VALIDATION_ERROR_EXPIRED);
    assert_eq!(with_text.to_string(), "Token is expired");
    assert_eq!(with_text.errors, VALIDATION_ERROR_EXPIRED);
    assert_eq!(with_text.inner, None);

    let bare = ValidationError { inner: None, errors: VALIDATION_ERROR_SIGNATURE_INVALID, text: String::new() };
    assert_eq!(bare.to_string(), "token is invalid", "with nothing to say the error still names itself");
    assert!(std::error::Error::source(&bare).is_none());
}

#[test]
fn a_bad_signature_is_an_error_of_its_own() {
    assert_eq!(err_signature_invalid().to_string(), "signature is invalid");
}

#[test]
fn a_claim_that_names_no_time_limit_is_always_valid() {
    assert!(StandardClaims::default().valid().is_ok());
}

#[test]
fn an_expiry_behind_us_makes_the_token_expired() {
    let claims = StandardClaims { expires_at: now() - 10, ..Default::default() };
    let error = claims.valid().unwrap_err();
    assert_eq!(flags(&error).text, "Token is expired");
    assert_ne!(flags(&error).errors & VALIDATION_ERROR_EXPIRED, 0);
}

#[test]
fn a_token_used_before_it_was_issued_is_refused() {
    let claims = StandardClaims { issued_at: now() + 3_600, ..Default::default() };
    let error = claims.valid().unwrap_err();
    assert_eq!(flags(&error).text, "Token used before issued");
    assert_ne!(flags(&error).errors & VALIDATION_ERROR_ISSUED_AT, 0);
}

#[test]
fn a_token_that_has_not_started_yet_is_refused() {
    let claims = StandardClaims { not_before: now() + 3_600, ..Default::default() };
    let error = claims.valid().unwrap_err();
    assert_eq!(flags(&error).text, "Token is not valid yet");
    assert_ne!(flags(&error).errors & VALIDATION_ERROR_NOT_VALID_YET, 0);
}

#[test]
fn the_first_flag_in_priority_order_is_the_one_a_caller_hears() {
    let all = StandardClaims { expires_at: now() - 10, issued_at: now() + 3_600, not_before: now() + 3_600, ..Default::default() };
    let error = all.valid().unwrap_err();
    assert_eq!(flags(&error).text, "Token is expired", "expiry outranks every other complaint");
    assert_eq!(flags(&error).errors, VALIDATION_ERROR_EXPIRED | VALIDATION_ERROR_ISSUED_AT | VALIDATION_ERROR_NOT_VALID_YET, "all three flags are still carried");

    let issued_and_pending = StandardClaims { issued_at: now() + 3_600, not_before: now() + 3_600, ..Default::default() };
    assert_eq!(flags(&issued_and_pending.valid().unwrap_err()).text, "Token used before issued");

    let live = StandardClaims { expires_at: now() + 3_600, issued_at: now() - 10, not_before: now() - 10, ..Default::default() };
    assert!(live.valid().is_ok(), "a token inside all three windows is valid");
}

#[test]
fn the_time_claims_of_a_map_are_read_as_numbers_only() {
    let mut claims = MapClaims::new();
    assert!(map_claims_valid(&claims).is_ok(), "no time claim means no limit");

    claims.insert("exp".to_string(), serde_json::Value::from("1700000000"));
    assert!(map_claims_valid(&claims).is_ok(), "a text expiry is not a number, so it sets no limit");

    claims.clear();
    claims.insert("exp".to_string(), serde_json::Value::from(now() - 10));
    assert_eq!(flags(&map_claims_valid(&claims).unwrap_err()).text, "Token is expired");

    claims.clear();
    claims.insert("iat".to_string(), serde_json::Value::from(now() + 3_600));
    assert_eq!(flags(&map_claims_valid(&claims).unwrap_err()).text, "Token used before issued");

    claims.clear();
    claims.insert("nbf".to_string(), serde_json::Value::from(now() + 3_600));
    assert_eq!(flags(&map_claims_valid(&claims).unwrap_err()).text, "Token is not valid yet");

    claims.clear();
    claims.insert("exp".to_string(), serde_json::Value::from(now() + 3_600));
    claims.insert("iat".to_string(), serde_json::Value::from(now() - 10));
    claims.insert("nbf".to_string(), serde_json::Value::from(now() - 10));
    assert!(map_claims_valid(&claims).is_ok());
}

#[test]
fn the_error_carries_the_flags_as_a_typed_error() {
    let error = anyhow::Error::new(new_validation_error("Token is expired", VALIDATION_ERROR_EXPIRED));
    let downcast = error.downcast::<ValidationError>().unwrap();
    assert_eq!(downcast.errors, VALIDATION_ERROR_EXPIRED);
}