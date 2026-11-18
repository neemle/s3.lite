//! `jwt_v4`: claims types (`MapClaims`, `RegisteredClaims`, `StandardClaims`), `NumericDate`, `ClaimStrings`.
use crate::common::now;
use s3lite_auth::jwt_v4::{self as jwt, ClaimStrings, Claims, MapClaims, MapClaimsExt, NumericDate};
use s3lite_time::Timestamp;
use serde_json::{json, Value};

fn map(v: Value) -> MapClaims {
    v.as_object().unwrap().clone()
}

fn flags(r: anyhow::Result<()>) -> u32 {
    r.unwrap_err().downcast_ref::<jwt::ValidationError>().unwrap().errors
}

fn at(secs: i64) -> Timestamp {
    Timestamp::from_unix(secs, 0).unwrap()
}

#[test]
fn map_claims_time_checks_compare_against_numbers_and_numeric_strings() {
    let c = map(json!({"exp": 100, "iat": 50.5, "nbf": "40"}));
    assert!(c.verify_expires_at(100, true) && !c.verify_expires_at(101, true));
    assert!(c.verify_issued_at(51, true) && !c.verify_issued_at(50, true));
    assert!(c.verify_not_before(40, true) && !c.verify_not_before(39, true));
}

#[test]
fn map_claims_missing_or_non_numeric_values_follow_the_required_flag() {
    for c in [map(json!({})), map(json!({"exp": true, "iat": [], "nbf": "soon"}))] {
        assert!(c.verify_expires_at(1, false) && c.verify_issued_at(1, false) && c.verify_not_before(1, false));
        assert!(!c.verify_expires_at(1, true) && !c.verify_issued_at(1, true) && !c.verify_not_before(1, true));
    }
}

#[test]
fn map_claims_audience_and_issuer() {
    let c = map(json!({"aud": ["a", "b", 3], "iss": "me"}));
    assert!(c.verify_audience("b", true) && !c.verify_audience("c", true));
    assert!(map(json!({"aud": "a"})).verify_audience("a", true));
    assert!(!map(json!({"aud": "a"})).verify_audience("b", false));
    assert!(map(json!({})).verify_audience("x", false) && !map(json!({})).verify_audience("x", true));
    assert!(
        map(json!({"aud": 5})).verify_audience("x", false),
        "an unusable value counts as missing"
    );
    assert!(c.verify_issuer("me", true) && !c.verify_issuer("you", true));
    assert!(map(json!({})).verify_issuer("x", false) && !map(json!({})).verify_issuer("x", true));
    assert!(map(json!({"iss": 1})).verify_issuer("x", false));
}

#[test]
fn map_claims_valid_reports_each_time_claim() {
    let n = now();
    map(json!({})).valid().unwrap();
    map(json!({"exp": n + 60, "iat": n - 1, "nbf": n - 1})).valid().unwrap();
    let e = map(json!({"exp": n - 60})).valid().unwrap_err();
    assert_eq!(e.to_string(), "Token is expired");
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
    let mut c = map(json!({"b": 1, "a": [true]}));
    assert_eq!(c.to_json().unwrap(), br#"{"b":1,"a":[true]}"#);
    c.from_json(br#"{"x":"y"}"#).unwrap();
    assert_eq!(c, map(json!({"x": "y"})));
    assert!(c.from_json(b"[1]").is_err());
    assert!(c.from_json(b"").is_err());
    assert_eq!(c, map(json!({"x": "y"})), "a failed decode keeps the old claims");
}

#[test]
fn numeric_dates_deserialize_numbers_and_numeric_strings() {
    let parse = |s: &str| serde_json::from_str::<NumericDate>(s);
    assert_eq!(parse("1700000000").unwrap().time(), at(1_700_000_000));
    assert_eq!(parse("10.5").unwrap().time(), Timestamp::from_unix(10, 500_000_000).unwrap());
    assert_eq!(parse(r#""12""#).unwrap().time(), at(12));
    assert_eq!(parse("-1.5").unwrap().time(), Timestamp::from_unix(-2, 500_000_000).unwrap());
    assert!(parse("true").unwrap_err().to_string().contains("invalid numeric date"));
    assert!(parse(r#""soon""#).is_err());
    assert!(parse("1e20")
        .unwrap_err()
        .to_string()
        .contains("numeric date out of range"));
}

#[test]
fn claim_strings_serialize_one_value_as_a_string() {
    assert_eq!(
        serde_json::to_string(&ClaimStrings(vec!["a".into()])).unwrap(),
        r#""a""#
    );
    assert_eq!(
        serde_json::to_string(&ClaimStrings(vec!["a".into(), "b".into()])).unwrap(),
        r#"["a","b"]"#
    );
    assert_eq!(serde_json::to_string(&ClaimStrings(vec![])).unwrap(), "[]");
}

#[test]
fn claim_strings_deserialize_null_string_and_array() {
    let parse = |s: &str| serde_json::from_str::<ClaimStrings>(s);
    assert_eq!(parse("null").unwrap(), ClaimStrings(vec![]));
    assert_eq!(parse(r#""a""#).unwrap(), ClaimStrings(vec!["a".into()]));
    assert_eq!(
        parse(r#"["a","b"]"#).unwrap(),
        ClaimStrings(vec!["a".into(), "b".into()])
    );
    assert!(parse(r#"["a",1]"#)
        .unwrap_err()
        .to_string()
        .contains("invalid audience value"));
    assert!(parse("5").unwrap_err().to_string().contains("invalid audience type"));
}

#[test]
fn registered_claims_verifiers() {
    let c = jwt::RegisteredClaims {
        issuer: "iss".into(),
        audience: ClaimStrings(vec!["a".into()]),
        expires_at: Some(NumericDate(at(100))),
        not_before: Some(NumericDate(at(50))),
        issued_at: Some(NumericDate(at(40))),
        ..Default::default()
    };
    assert!(
        c.verify_expires_at(at(99), true) && !c.verify_expires_at(at(100), true),
        "exp is exclusive"
    );
    assert!(c.verify_not_before(at(50), true) && !c.verify_not_before(at(49), true));
    assert!(c.verify_issued_at(at(40), true) && !c.verify_issued_at(at(39), true));
    assert!(c.verify_audience("a", true) && !c.verify_audience("b", true));
    assert!(c.verify_issuer("iss", true) && !c.verify_issuer("other", true));
    let empty = jwt::RegisteredClaims::default();
    assert!(empty.verify_expires_at(at(1), false) && !empty.verify_expires_at(at(1), true));
    assert!(empty.verify_not_before(at(1), false) && !empty.verify_not_before(at(1), true));
    assert!(empty.verify_issued_at(at(1), false) && !empty.verify_issued_at(at(1), true));
    assert!(empty.verify_audience("x", false) && !empty.verify_audience("x", true));
    assert!(empty.verify_issuer("x", false) && !empty.verify_issuer("x", true));
}

#[test]
fn registered_claims_valid_reports_lowercase_texts() {
    let n = now();
    let with = |exp: Option<i64>, iat: Option<i64>, nbf: Option<i64>| jwt::RegisteredClaims {
        expires_at: exp.map(|s| NumericDate(at(s))),
        issued_at: iat.map(|s| NumericDate(at(s))),
        not_before: nbf.map(|s| NumericDate(at(s))),
        ..Default::default()
    };
    with(None, None, None).valid().unwrap();
    with(Some(n + 60), Some(n - 1), Some(n - 1)).valid().unwrap();
    let e = with(Some(n - 60), None, None).valid().unwrap_err();
    assert_eq!(e.to_string(), "token is expired");
    assert_eq!(
        with(None, Some(n + 60), None).valid().unwrap_err().to_string(),
        "token used before issued"
    );
    assert_eq!(
        with(None, None, Some(n + 60)).valid().unwrap_err().to_string(),
        "token is not valid yet"
    );
    assert_eq!(
        flags(with(Some(n - 60), Some(n + 60), None).valid()),
        jwt::VALIDATION_ERROR_EXPIRED | jwt::VALIDATION_ERROR_ISSUED_AT
    );
}

#[test]
fn standard_claims_verifiers() {
    let c = jwt::StandardClaims {
        audience: "a".into(),
        expires_at: 100,
        issued_at: 40,
        issuer: "iss".into(),
        not_before: 50,
        ..Default::default()
    };
    assert!(
        c.verify_expires_at(100, true) && !c.verify_expires_at(101, true),
        "exp is inclusive here"
    );
    assert!(c.verify_issued_at(40, true) && !c.verify_issued_at(39, true));
    assert!(c.verify_not_before(50, true) && !c.verify_not_before(49, true));
    assert!(c.verify_audience("a", true) && !c.verify_audience("b", true));
    assert!(c.verify_issuer("iss", true) && !c.verify_issuer("x", true));
    let empty = jwt::StandardClaims::default();
    assert!(empty.verify_expires_at(1, false) && !empty.verify_expires_at(1, true));
    assert!(empty.verify_issued_at(1, false) && !empty.verify_issued_at(1, true));
    assert!(empty.verify_not_before(1, false) && !empty.verify_not_before(1, true));
    assert!(empty.verify_audience("x", false) && !empty.verify_audience("x", true));
    assert!(empty.verify_issuer("x", false) && !empty.verify_issuer("x", true));
}

#[test]
fn standard_claims_valid_names_the_expiry_delta() {
    let n = now();
    jwt::StandardClaims::default().valid().unwrap();
    jwt::StandardClaims {
        expires_at: n + 60,
        issued_at: n - 1,
        not_before: n - 1,
        ..Default::default()
    }
    .valid()
    .unwrap();
    let e = jwt::StandardClaims {
        expires_at: n - 30,
        ..Default::default()
    }
    .valid()
    .unwrap_err();
    let text = e.to_string();
    assert!(
        text.starts_with("token is expired by ") && text.ends_with('s'),
        "{text}"
    );
}

#[test]
fn standard_claims_valid_names_issued_at_and_not_before() {
    let n = now();
    assert_eq!(
        jwt::StandardClaims {
            issued_at: n + 60,
            ..Default::default()
        }
        .valid()
        .unwrap_err()
        .to_string(),
        "Token used before issued"
    );
    let late = jwt::StandardClaims {
        not_before: n + 60,
        ..Default::default()
    }
    .valid();
    assert_eq!(late.unwrap_err().to_string(), "Token is not valid yet");
}

#[test]
fn standard_claims_json_skips_zero_values() {
    let c = jwt::StandardClaims {
        subject: "s".into(),
        expires_at: 5,
        ..Default::default()
    };
    let v: Value = serde_json::from_slice(&c.to_json().unwrap()).unwrap();
    assert_eq!(v, json!({"sub": "s", "exp": 5}));
    let mut back = jwt::StandardClaims::default();
    back.from_json(&c.to_json().unwrap()).unwrap();
    assert_eq!(back, c);
    let e = back.from_json(b"[]").unwrap_err();
    assert!(
        e.to_string().contains("non-object"),
        "a JSON array must not fill the fields by position: {e}"
    );
    assert!(back.from_json(b"null").is_err());
    assert!(back.from_json(b"{").is_err());
    assert_eq!(back, c, "failed decodes leave the claims alone");
}
