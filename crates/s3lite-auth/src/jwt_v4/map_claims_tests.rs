use super::*;
use crate::jwt_v4::{Claims, ValidationError};
use crate::jwt_v4::{VALIDATION_ERROR_EXPIRED, VALIDATION_ERROR_ISSUED_AT, VALIDATION_ERROR_NOT_VALID_YET};

fn with_times(pairs: &[(&str, i64)]) -> MapClaims {
    let mut claims = MapClaims::new();
    for (name, value) in pairs {
        claims.insert((*name).to_string(), Value::from(*value));
    }
    claims
}

#[test]
fn a_time_claim_that_is_absent_is_only_a_problem_when_it_is_demanded() {
    let empty = MapClaims::new();
    for demanded in [false, true] {
        assert_eq!(empty.verify_expires_at(1_700_000_000, demanded), !demanded);
        assert_eq!(empty.verify_issued_at(1_700_000_000, demanded), !demanded);
        assert_eq!(empty.verify_not_before(1_700_000_000, demanded), !demanded);
    }
}

#[test]
fn a_time_claim_is_compared_at_its_own_boundary() {
    let expiring = with_times(&[("exp", 2_000_000_000)]);
    assert!(expiring.verify_expires_at(2_000_000_000, true), "a token is still valid in the second it expires");
    assert!(!expiring.verify_expires_at(2_000_000_001, true), "one second later it is gone");

    let issued = with_times(&[("iat", 1_000_000_000)]);
    assert!(issued.verify_issued_at(1_000_000_000, true));
    assert!(!issued.verify_issued_at(999_999_999, true), "a token cannot be used before it was issued");

    let not_before = with_times(&[("nbf", 1_000_000_000)]);
    assert!(not_before.verify_not_before(1_000_000_000, true));
    assert!(!not_before.verify_not_before(999_999_999, true));
}

#[test]
fn a_time_claim_written_as_a_string_is_still_a_time() {
    let mut claims = MapClaims::new();
    claims.insert("exp".to_string(), Value::from("2000000000"));
    assert!(claims.verify_expires_at(1_000_000_000, true));
    claims.insert("iat".to_string(), Value::from("1000000000"));
    assert!(claims.verify_issued_at(1_000_000_000, true));
    claims.insert("nbf".to_string(), Value::from("1000000000"));
    assert!(claims.verify_not_before(1_000_000_000, true));

    claims.insert("exp".to_string(), Value::String("soon".to_string()));
    assert!(!claims.verify_expires_at(1_000_000_000, true), "a claim that is not a number cannot answer a demand");
    assert!(claims.verify_expires_at(1_000_000_000, false), "nor can it break a token nobody demanded it for");
    claims.insert("iat".to_string(), Value::Bool(true));
    assert!(!claims.verify_issued_at(1_000_000_000, true));
    claims.insert("nbf".to_string(), Value::Null);
    assert!(!claims.verify_not_before(1_000_000_000, true));
}

#[test]
fn each_broken_time_claim_names_itself() {
    let now = now_unix();

    let good = with_times(&[("exp", now + 60), ("iat", now - 60), ("nbf", now - 5)]);
    assert!(good.valid().is_ok(), "a token inside all three windows is valid");

    let expired = with_times(&[("exp", now - 1)]);
    let error = expired.valid().err().expect("an expiry behind us is a failure");
    let validation = error.downcast_ref::<ValidationError>().expect("the claims report a validation error");
    assert!(validation.is(VALIDATION_ERROR_EXPIRED));
    assert_eq!(validation.text, "Token is expired");

    let early = with_times(&[("iat", now + 60)]);
    let error = early.valid().err().expect("issued in the future");
    let validation = error.downcast_ref::<ValidationError>().expect("a validation error");
    assert!(validation.is(VALIDATION_ERROR_ISSUED_AT));
    assert_eq!(validation.text, "Token used before issued");

    let future = with_times(&[("nbf", now + 60)]);
    let error = future.valid().err().expect("not valid yet");
    let validation = error.downcast_ref::<ValidationError>().expect("a validation error");
    assert!(validation.is(VALIDATION_ERROR_NOT_VALID_YET));
    assert_eq!(validation.text, "Token is not valid yet");
}

#[test]
fn every_broken_claim_sets_its_flag_and_the_last_one_writes_the_text() {
    let now = now_unix();
    let all_bad = with_times(&[("exp", now - 1), ("iat", now + 60), ("nbf", now + 60)]);
    let error = all_bad.valid().err().expect("three broken claims");
    let validation = error.downcast_ref::<ValidationError>().expect("a validation error");
    assert_eq!(
        validation.errors,
        VALIDATION_ERROR_EXPIRED | VALIDATION_ERROR_ISSUED_AT | VALIDATION_ERROR_NOT_VALID_YET,
        "every broken claim is reported, not only the first"
    );
    assert_eq!(validation.text, "Token is not valid yet", "the text is the last complaint, as in v4");
}

#[test]
fn the_claims_round_trip_through_json() {
    let mut claims = with_times(&[("exp", 5)]);
    claims.insert("sub".to_string(), Value::String("qwen".to_string()));
    let encoded = claims.to_json().expect("a map of claims always encodes");
    assert_eq!(String::from_utf8(encoded.clone()).expect("json is utf-8"), r#"{"exp":5,"sub":"qwen"}"#);

    let mut decoded = MapClaims::new();
    decoded.from_json(&encoded).expect("the same json decodes back");
    assert_eq!(decoded, claims);

    let mut broken = MapClaims::new();
    let error = broken.from_json(b"not json").err().expect("a payload that is not json is refused");
    assert!(error.to_string().contains("expected"), "the decoder explains itself: {error}");
}
