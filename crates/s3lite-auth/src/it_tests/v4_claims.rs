//! `jwt_v4`: the claims of a parsed token (`MapClaims`): time checks, validation and JSON.
use crate::it_tests::common::now;
use crate::jwt_v4::{self as jwt, Claims, MapClaims, MapClaimsExt};
use serde_json::{json, Value};

fn map(value: Value) -> MapClaims {
    value.as_object().unwrap().clone()
}

fn flags(result: anyhow::Result<()>) -> u32 {
    result.unwrap_err().downcast_ref::<jwt::ValidationError>().unwrap().errors
}

#[test]
fn map_claims_time_checks_compare_against_numbers_and_numeric_strings() {
    let claims = map(json!({"exp": 100, "iat": 50.5, "nbf": "40"}));
    assert!(claims.verify_expires_at(100, true) && !claims.verify_expires_at(101, true));
    assert!(claims.verify_issued_at(51, true) && !claims.verify_issued_at(50, true));
    assert!(claims.verify_not_before(40, true) && !claims.verify_not_before(39, true));
}

#[test]
fn map_claims_missing_or_non_numeric_values_follow_the_required_flag() {
    for claims in [map(json!({})), map(json!({"exp": true, "iat": [], "nbf": "soon"}))] {
        assert!(claims.verify_expires_at(1, false) && claims.verify_issued_at(1, false) && claims.verify_not_before(1, false));
        assert!(!claims.verify_expires_at(1, true) && !claims.verify_issued_at(1, true) && !claims.verify_not_before(1, true));
    }
}

#[test]
fn map_claims_valid_reports_each_time_claim() {
    let n = now();
    map(json!({})).valid().unwrap();
    map(json!({"exp": n + 60, "iat": n - 1, "nbf": n - 1})).valid().unwrap();
    let err = map(json!({"exp": n - 60})).valid().unwrap_err();
    assert_eq!(err.to_string(), "Token is expired");
    assert_eq!(flags(map(json!({"iat": n + 60})).valid()), jwt::VALIDATION_ERROR_ISSUED_AT);
    assert_eq!(
        map(json!({"iat": n + 60})).valid().unwrap_err().to_string(),
        "Token used before issued"
    );
    assert_eq!(
        flags(map(json!({"nbf": n + 60})).valid()),
        jwt::VALIDATION_ERROR_NOT_VALID_YET
    );
    assert_eq!(
        map(json!({"nbf": n + 60})).valid().unwrap_err().to_string(),
        "Token is not valid yet"
    );
    let all = map(json!({"exp": n - 60, "iat": n + 60, "nbf": n + 60}));
    assert_eq!(
        flags(all.valid()),
        jwt::VALIDATION_ERROR_EXPIRED | jwt::VALIDATION_ERROR_ISSUED_AT | jwt::VALIDATION_ERROR_NOT_VALID_YET
    );
    assert_eq!(
        all.valid().unwrap_err().to_string(),
        "Token is not valid yet",
        "the last failing check names the error"
    );
}

#[test]
fn map_claims_json_round_trip() {
    let mut claims = map(json!({"b": 1, "a": [true]}));
    assert_eq!(claims.to_json().unwrap(), br#"{"b":1,"a":[true]}"#);
    claims.from_json(br#"{"x":"y"}"#).unwrap();
    assert_eq!(claims, map(json!({"x": "y"})));
    assert!(claims.from_json(b"[1]").is_err());
    assert!(claims.from_json(b"").is_err());
    assert_eq!(claims, map(json!({"x": "y"})), "a failed decode keeps the old claims");
}
