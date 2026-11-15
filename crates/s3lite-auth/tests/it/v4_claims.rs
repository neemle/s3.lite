//! `jwt_v4`: claims types (`MapClaims`, `RegisteredClaims`, `StandardClaims`), `NumericDate`, `ClaimStrings`.
use crate::common::now;
use s3lite_auth::jwt_v4::{self as jwt, ClaimStrings, Claims, MapClaims, MapClaimsExt, NumericDate};
use s3lite_time::Timestamp;
use serde_json::{json, Value};

fn map(v: Value) -> MapClaims {
    v.as_object().unwrap().clone()
}

fn flags(r: anyhow::Result<()>) -> u32 {
    r.unwrap_err().downcast_ref::<jwt::ValidationError>().unwrap().Errors
}

fn at(secs: i64) -> Timestamp {
    Timestamp::from_unix(secs, 0).unwrap()
}

#[test]
fn map_claims_time_checks_compare_against_numbers_and_numeric_strings() {
    let c = map(json!({"exp": 100, "iat": 50.5, "nbf": "40"}));
    assert!(c.VerifyExpiresAt(100, true) && !c.VerifyExpiresAt(101, true));
    assert!(c.VerifyIssuedAt(51, true) && !c.VerifyIssuedAt(50, true));
    assert!(c.VerifyNotBefore(40, true) && !c.VerifyNotBefore(39, true));
}

#[test]
fn map_claims_missing_or_non_numeric_values_follow_the_required_flag() {
    for c in [map(json!({})), map(json!({"exp": true, "iat": [], "nbf": "soon"}))] {
        assert!(c.VerifyExpiresAt(1, false) && c.VerifyIssuedAt(1, false) && c.VerifyNotBefore(1, false));
        assert!(!c.VerifyExpiresAt(1, true) && !c.VerifyIssuedAt(1, true) && !c.VerifyNotBefore(1, true));
    }
}

#[test]
fn map_claims_audience_and_issuer() {
    let c = map(json!({"aud": ["a", "b", 3], "iss": "me"}));
    assert!(c.VerifyAudience("b", true) && !c.VerifyAudience("c", true));
    assert!(map(json!({"aud": "a"})).VerifyAudience("a", true));
    assert!(!map(json!({"aud": "a"})).VerifyAudience("b", false));
    assert!(map(json!({})).VerifyAudience("x", false) && !map(json!({})).VerifyAudience("x", true));
    assert!(
        map(json!({"aud": 5})).VerifyAudience("x", false),
        "an unusable value counts as missing"
    );
    assert!(c.VerifyIssuer("me", true) && !c.VerifyIssuer("you", true));
    assert!(map(json!({})).VerifyIssuer("x", false) && !map(json!({})).VerifyIssuer("x", true));
    assert!(map(json!({"iss": 1})).VerifyIssuer("x", false));
}

#[test]
fn map_claims_valid_reports_each_time_claim() {
    let n = now();
    map(json!({})).Valid().unwrap();
    map(json!({"exp": n + 60, "iat": n - 1, "nbf": n - 1})).Valid().unwrap();
    let e = map(json!({"exp": n - 60})).Valid().unwrap_err();
    assert_eq!(e.to_string(), "Token is expired");
    assert_eq!(flags(map(json!({"iat": n + 60})).Valid()), jwt::ValidationErrorIssuedAt);
    assert_eq!(
        map(json!({"iat": n + 60})).Valid().unwrap_err().to_string(),
        "Token used before issued"
    );
    assert_eq!(
        flags(map(json!({"nbf": n + 60})).Valid()),
        jwt::ValidationErrorNotValidYet
    );
    assert_eq!(
        map(json!({"nbf": n + 60})).Valid().unwrap_err().to_string(),
        "Token is not valid yet"
    );
    let all = map(json!({"exp": n - 60, "iat": n + 60, "nbf": n + 60}));
    assert_eq!(
        flags(all.Valid()),
        jwt::ValidationErrorExpired | jwt::ValidationErrorIssuedAt | jwt::ValidationErrorNotValidYet
    );
    assert_eq!(
        all.Valid().unwrap_err().to_string(),
        "Token is not valid yet",
        "the last failing check names the error"
    );
}

#[test]
fn map_claims_json_round_trip() {
    let mut c = map(json!({"b": 1, "a": [true]}));
    assert_eq!(c.ToJSON().unwrap(), br#"{"b":1,"a":[true]}"#);
    c.FromJSON(br#"{"x":"y"}"#).unwrap();
    assert_eq!(c, map(json!({"x": "y"})));
    assert!(c.FromJSON(b"[1]").is_err());
    assert!(c.FromJSON(b"").is_err());
    assert_eq!(c, map(json!({"x": "y"})), "a failed decode keeps the old claims");
}

#[test]
fn numeric_dates_serialize_as_seconds() {
    let d = jwt::NewNumericDate(at(1_700_000_000));
    assert_eq!(serde_json::to_string(&d).unwrap(), "1700000000");
    assert_eq!(d.Time(), at(1_700_000_000));
    let frac = NumericDate(Timestamp::from_unix(10, 500_000_000).unwrap());
    assert_eq!(serde_json::to_string(&frac).unwrap(), "10.5");
}

#[test]
fn numeric_dates_deserialize_numbers_and_numeric_strings() {
    let parse = |s: &str| serde_json::from_str::<NumericDate>(s);
    assert_eq!(parse("1700000000").unwrap().Time(), at(1_700_000_000));
    assert_eq!(parse("10.5").unwrap().Time(), Timestamp::from_unix(10, 500_000_000).unwrap());
    assert_eq!(parse(r#""12""#).unwrap().Time(), at(12));
    assert_eq!(parse("-1.5").unwrap().Time(), Timestamp::from_unix(-2, 500_000_000).unwrap());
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
fn registered_claims_use_the_registered_names_and_skip_empty_values() {
    let c = jwt::RegisteredClaims {
        Issuer: "iss".into(),
        Subject: "sub".into(),
        Audience: ClaimStrings(vec!["a".into(), "b".into()]),
        ExpiresAt: Some(jwt::NewNumericDate(at(300))),
        NotBefore: Some(jwt::NewNumericDate(at(100))),
        IssuedAt: Some(jwt::NewNumericDate(at(200))),
        ID: "id".into(),
    };
    let v: Value = serde_json::from_slice(&c.ToJSON().unwrap()).unwrap();
    assert_eq!(
        v,
        json!({"iss": "iss", "sub": "sub", "aud": ["a", "b"], "exp": 300, "nbf": 100, "iat": 200, "jti": "id"})
    );
    let mut back = jwt::RegisteredClaims::default();
    back.FromJSON(&c.ToJSON().unwrap()).unwrap();
    assert_eq!(back, c);
    assert_eq!(jwt::RegisteredClaims::default().ToJSON().unwrap(), b"{}");
    assert!(back.FromJSON(b"{").is_err());
    assert!(back.FromJSON(br#"["me","sub"]"#).is_err(), "no positional decoding");
    assert!(back.FromJSON(b"12").is_err());
}

#[test]
fn registered_claims_verifiers() {
    let c = jwt::RegisteredClaims {
        Issuer: "iss".into(),
        Audience: ClaimStrings(vec!["a".into()]),
        ExpiresAt: Some(NumericDate(at(100))),
        NotBefore: Some(NumericDate(at(50))),
        IssuedAt: Some(NumericDate(at(40))),
        ..Default::default()
    };
    assert!(
        c.VerifyExpiresAt(at(99), true) && !c.VerifyExpiresAt(at(100), true),
        "exp is exclusive"
    );
    assert!(c.VerifyNotBefore(at(50), true) && !c.VerifyNotBefore(at(49), true));
    assert!(c.VerifyIssuedAt(at(40), true) && !c.VerifyIssuedAt(at(39), true));
    assert!(c.VerifyAudience("a", true) && !c.VerifyAudience("b", true));
    assert!(c.VerifyIssuer("iss", true) && !c.VerifyIssuer("other", true));
    let empty = jwt::RegisteredClaims::default();
    assert!(empty.VerifyExpiresAt(at(1), false) && !empty.VerifyExpiresAt(at(1), true));
    assert!(empty.VerifyNotBefore(at(1), false) && !empty.VerifyNotBefore(at(1), true));
    assert!(empty.VerifyIssuedAt(at(1), false) && !empty.VerifyIssuedAt(at(1), true));
    assert!(empty.VerifyAudience("x", false) && !empty.VerifyAudience("x", true));
    assert!(empty.VerifyIssuer("x", false) && !empty.VerifyIssuer("x", true));
}

#[test]
fn registered_claims_valid_reports_lowercase_texts() {
    let n = now();
    let with = |exp: Option<i64>, iat: Option<i64>, nbf: Option<i64>| jwt::RegisteredClaims {
        ExpiresAt: exp.map(|s| NumericDate(at(s))),
        IssuedAt: iat.map(|s| NumericDate(at(s))),
        NotBefore: nbf.map(|s| NumericDate(at(s))),
        ..Default::default()
    };
    with(None, None, None).Valid().unwrap();
    with(Some(n + 60), Some(n - 1), Some(n - 1)).Valid().unwrap();
    let e = with(Some(n - 60), None, None).Valid().unwrap_err();
    assert_eq!(e.to_string(), "token is expired");
    assert_eq!(
        with(None, Some(n + 60), None).Valid().unwrap_err().to_string(),
        "token used before issued"
    );
    assert_eq!(
        with(None, None, Some(n + 60)).Valid().unwrap_err().to_string(),
        "token is not valid yet"
    );
    assert_eq!(
        flags(with(Some(n - 60), Some(n + 60), None).Valid()),
        jwt::ValidationErrorExpired | jwt::ValidationErrorIssuedAt
    );
}

#[test]
fn standard_claims_verifiers() {
    let c = jwt::StandardClaims {
        Audience: "a".into(),
        ExpiresAt: 100,
        IssuedAt: 40,
        Issuer: "iss".into(),
        NotBefore: 50,
        ..Default::default()
    };
    assert!(
        c.VerifyExpiresAt(100, true) && !c.VerifyExpiresAt(101, true),
        "exp is inclusive here"
    );
    assert!(c.VerifyIssuedAt(40, true) && !c.VerifyIssuedAt(39, true));
    assert!(c.VerifyNotBefore(50, true) && !c.VerifyNotBefore(49, true));
    assert!(c.VerifyAudience("a", true) && !c.VerifyAudience("b", true));
    assert!(c.VerifyIssuer("iss", true) && !c.VerifyIssuer("x", true));
    let empty = jwt::StandardClaims::default();
    assert!(empty.VerifyExpiresAt(1, false) && !empty.VerifyExpiresAt(1, true));
    assert!(empty.VerifyIssuedAt(1, false) && !empty.VerifyIssuedAt(1, true));
    assert!(empty.VerifyNotBefore(1, false) && !empty.VerifyNotBefore(1, true));
    assert!(empty.VerifyAudience("x", false) && !empty.VerifyAudience("x", true));
    assert!(empty.VerifyIssuer("x", false) && !empty.VerifyIssuer("x", true));
}

#[test]
fn standard_claims_valid_names_the_expiry_delta() {
    let n = now();
    jwt::StandardClaims::default().Valid().unwrap();
    jwt::StandardClaims {
        ExpiresAt: n + 60,
        IssuedAt: n - 1,
        NotBefore: n - 1,
        ..Default::default()
    }
    .Valid()
    .unwrap();
    let e = jwt::StandardClaims {
        ExpiresAt: n - 30,
        ..Default::default()
    }
    .Valid()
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
            IssuedAt: n + 60,
            ..Default::default()
        }
        .Valid()
        .unwrap_err()
        .to_string(),
        "Token used before issued"
    );
    let late = jwt::StandardClaims {
        NotBefore: n + 60,
        ..Default::default()
    }
    .Valid();
    assert_eq!(late.unwrap_err().to_string(), "Token is not valid yet");
}

#[test]
fn standard_claims_json_skips_zero_values() {
    let c = jwt::StandardClaims {
        Subject: "s".into(),
        ExpiresAt: 5,
        ..Default::default()
    };
    let v: Value = serde_json::from_slice(&c.ToJSON().unwrap()).unwrap();
    assert_eq!(v, json!({"sub": "s", "exp": 5}));
    let mut back = jwt::StandardClaims::default();
    back.FromJSON(&c.ToJSON().unwrap()).unwrap();
    assert_eq!(back, c);
    let e = back.FromJSON(b"[]").unwrap_err();
    assert!(
        e.to_string().contains("non-object"),
        "a JSON array must not fill the fields by position: {e}"
    );
    assert!(back.FromJSON(b"null").is_err());
    assert!(back.FromJSON(b"{").is_err());
    assert_eq!(back, c, "failed decodes leave the claims alone");
}
