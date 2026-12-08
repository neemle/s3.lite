//! `jwt`: claims types, the `base_claims` / `jsonparser` stand-ins and the HMAC building blocks.
use crate::common::now;
use s3lite_auth::jwt::{self, jsonparser, base_claims};
use serde_json::json;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn flags(result: anyhow::Result<()>) -> u32 {
    result.unwrap_err().downcast_ref::<base_claims::ValidationError>().unwrap().errors
}

#[test]
fn validation_error_display_prefers_inner_then_text() {
    let err = base_claims::ValidationError {
        inner: Some("inner".into()),
        errors: 1,
        text: "text".into(),
    };
    assert_eq!(err.to_string(), "inner");
    let err = base_claims::new_validation_error("only text", base_claims::VALIDATION_ERROR_ID);
    assert_eq!((err.to_string().as_str(), err.errors), ("only text", 1 << 8));
    let err = base_claims::new_validation_error("", 0);
    assert_eq!(err.to_string(), "token is invalid");
}

#[test]
fn validation_flag_values_are_the_reference_bit_positions() {
    let all = [
        base_claims::VALIDATION_ERROR_MALFORMED,
        base_claims::VALIDATION_ERROR_UNVERIFIABLE,
        base_claims::VALIDATION_ERROR_SIGNATURE_INVALID,
        base_claims::VALIDATION_ERROR_AUDIENCE,
        base_claims::VALIDATION_ERROR_EXPIRED,
        base_claims::VALIDATION_ERROR_ISSUED_AT,
        base_claims::VALIDATION_ERROR_ISSUER,
        base_claims::VALIDATION_ERROR_NOT_VALID_YET,
        base_claims::VALIDATION_ERROR_ID,
        base_claims::VALIDATION_ERROR_CLAIMS_INVALID,
    ];
    for (i, f) in all.iter().enumerate() {
        assert_eq!(*f, 1 << i);
    }
}

#[test]
fn jwtgo_standard_claims_valid_reports_the_time_flags() {
    let n = now();
    let ok = base_claims::StandardClaims {
        expires_at: n + 60,
        issued_at: n - 60,
        not_before: n - 60,
        ..Default::default()
    };
    ok.valid().unwrap();
    base_claims::StandardClaims::default().valid().unwrap();
    let expired = base_claims::StandardClaims {
        expires_at: n - 60,
        ..Default::default()
    };
    let err = expired.valid().unwrap_err();
    assert_eq!(err.to_string(), "Token is expired");
    assert_eq!(flags(expired.valid()), base_claims::VALIDATION_ERROR_EXPIRED);
}

#[test]
fn jwtgo_standard_claims_valid_reports_issued_at_and_not_before() {
    let n = now();
    let early = base_claims::StandardClaims {
        issued_at: n + 600,
        ..Default::default()
    };
    assert_eq!(flags(early.valid()), base_claims::VALIDATION_ERROR_ISSUED_AT);
    let not_yet = base_claims::StandardClaims {
        not_before: n + 600,
        ..Default::default()
    };
    assert_eq!(flags(not_yet.valid()), base_claims::VALIDATION_ERROR_NOT_VALID_YET);
    let all = base_claims::StandardClaims {
        expires_at: n - 60,
        issued_at: n + 600,
        not_before: n + 600,
        ..Default::default()
    };
    let f = flags(all.valid());
    assert_eq!(
        f,
        base_claims::VALIDATION_ERROR_EXPIRED | base_claims::VALIDATION_ERROR_ISSUED_AT | base_claims::VALIDATION_ERROR_NOT_VALID_YET
    );
    assert_eq!(
        all.valid().unwrap_err().to_string(),
        "Token is expired",
        "expiry is reported first"
    );
}

#[test]
fn jwtgo_map_claims_valid_reads_numeric_claims_only() {
    let n = now();
    let valid = |value: serde_json::Value| base_claims::map_claims_valid(value.as_object().unwrap());
    valid(json!({})).unwrap();
    valid(json!({"exp": n + 60, "iat": n - 1, "nbf": n - 1})).unwrap();
    valid(json!({"exp": "not a number", "iat": "x", "nbf": null})).unwrap();
    valid(json!({"exp": (n + 60) as f64 + 0.5})).unwrap();
    assert_eq!(flags(valid(json!({"exp": n - 1}))), base_claims::VALIDATION_ERROR_EXPIRED);
    assert_eq!(flags(valid(json!({"iat": n + 100}))), base_claims::VALIDATION_ERROR_ISSUED_AT);
    assert_eq!(flags(valid(json!({"nbf": n + 100}))), base_claims::VALIDATION_ERROR_NOT_VALID_YET);
}

#[test]
fn jwtgo_signature_error_text() {
    assert_eq!(base_claims::err_signature_invalid().to_string(), "signature is invalid");
}

#[test]
fn jsonparser_get_returns_raw_values() {
    let doc = r#"{"s":"text \u00e9","n":12,"o":{"a":1},"a":[1,2],"b":true,"z":null}"#.as_bytes();
    assert_eq!(jsonparser::get_value(doc, "s").unwrap().0, "text \u{e9}".as_bytes());
    let (raw, value_type, _) = jsonparser::get_value(doc, "n").unwrap();
    assert_eq!((raw.as_slice(), value_type), (&b"12"[..], jsonparser::ValueType::Number));
    assert_eq!(jsonparser::get_value(doc, "o").unwrap().1, jsonparser::ValueType::Object);
    assert_eq!(jsonparser::get_value(doc, "a").unwrap().0, b"[1,2]");
    assert_eq!(jsonparser::get_value(doc, "b").unwrap().1, jsonparser::ValueType::Boolean);
    assert_eq!(jsonparser::get_value(doc, "z").unwrap().1, jsonparser::ValueType::Null);
    assert_eq!(jsonparser::get_value(doc, "s").unwrap().1, jsonparser::ValueType::String);
    assert!(jsonparser::get_value(doc, "missing").is_err());
    assert!(jsonparser::get_value(b"{", "s").is_err());
}

#[test]
fn jsonparser_object_each_visits_members_in_document_order() {
    let mut seen = Vec::new();
    jsonparser::object_each(br#"{"b":"x","a":2}"#, |k, value, value_type, _| {
        seen.push((
            String::from_utf8(k.to_vec()).unwrap(),
            String::from_utf8(value.to_vec()).unwrap(),
            value_type,
        ));
        Ok(())
    })
    .unwrap();
    assert_eq!(
        seen,
        vec![
            ("b".to_string(), "x".to_string(), jsonparser::ValueType::String),
            ("a".to_string(), "2".to_string(), jsonparser::ValueType::Number),
        ],
        "string values are passed unquoted, other values as raw JSON"
    );
}

#[test]
fn jsonparser_object_each_errors() {
    let noop = |_: &[u8], _: &[u8], _: jsonparser::ValueType, _: usize| Ok(());
    assert!(jsonparser::object_each(b"[1]", noop)
        .unwrap_err()
        .to_string()
        .contains("not an object"));
    assert!(jsonparser::object_each(b"{", noop).is_err());
    let fail = |_: &[u8], _: &[u8], _: jsonparser::ValueType, _: usize| anyhow::bail!("callback says no");
    assert_eq!(
        jsonparser::object_each(br#"{"a":1}"#, fail).unwrap_err().to_string(),
        "callback says no"
    );
}

#[test]
fn jsonparser_scalar_parsers() {
    assert_eq!(jsonparser::parse_string(b"abc").unwrap(), "abc");
    assert!(jsonparser::parse_string(&[0xff, 0xfe]).is_err());
    assert_eq!(jsonparser::parse_int(b"-42").unwrap(), -42);
    assert!(jsonparser::parse_int(b"4.2").is_err());
    assert!(jsonparser::parse_int(&[0xff]).is_err());
}

#[test]
fn init_builds_the_three_hmac_signers_once() {
    jwt::init();
    jwt::init();
    let names: Vec<&str> = jwt::HMAC_SIGNERS.iter().map(|signer| signer.name.as_str()).collect();
    assert_eq!(names, ["HS256", "HS384", "HS512"]);
    let buffer = jwt::BASE64_BUF_POOL.get_value();
    assert_eq!(buffer.len(), jwt::BASE64_BUFFER_SIZE);
    assert_eq!(jwt::BASE64_BUFFER_SIZE, 65536);
}

#[test]
fn standard_claims_setters_and_validation() {
    let mut claims = *jwt::new_standard_claims();
    assert_eq!(claims.valid().unwrap_err().to_string(), "accessKey/sub missing");
    claims.set_access_key("AK");
    assert_eq!((claims.access_key.as_str(), claims.standard_claims.subject.as_str()), ("AK", "AK"));
    claims.valid().unwrap();
    let mut only_sub = *jwt::new_standard_claims();
    only_sub.standard_claims.subject = "S".into();
    only_sub.valid().unwrap();
    let expiry = SystemTime::now() + Duration::from_secs(60);
    claims.set_expiry(expiry);
    assert_eq!(
        claims.standard_claims.expires_at,
        expiry.duration_since(UNIX_EPOCH).unwrap().as_secs() as i64
    );
    claims.valid().unwrap();
    claims.set_expiry(UNIX_EPOCH - Duration::from_secs(5));
    assert_eq!(claims.standard_claims.expires_at, -5);
    assert_eq!(flags(claims.valid()), base_claims::VALIDATION_ERROR_EXPIRED);
}

#[test]
fn standard_claims_serialize_with_the_wire_names() {
    let mut claims = *jwt::new_standard_claims();
    claims.set_access_key("AK");
    claims.standard_claims.issuer = "iss".into();
    let value = serde_json::to_value(&claims).unwrap();
    assert_eq!(value["accessKey"], "AK");
    assert_eq!((value["sub"].as_str(), value["iss"].as_str()), (Some("AK"), Some("iss")));
    assert_eq!(value["exp"], 0);
    let back: jwt::StandardClaims = serde_json::from_value(value).unwrap();
    assert_eq!(back.access_key, "AK");
}

#[test]
fn map_claims_accessors() {
    let mut claims = *jwt::new_map_claims();
    claims.set("k", json!("v"));
    claims.set("n", json!(3));
    assert_eq!(claims.lookup("k"), ("v".to_string(), true));
    assert_eq!(
        claims.lookup("n"),
        (String::new(), false),
        "non-string values are reported as not found"
    );
    assert_eq!(claims.lookup("absent"), (String::new(), false));
    claims.delete("k");
    assert_eq!(claims.lookup("k"), (String::new(), false));
    assert_eq!(claims.map().len(), 1);
    assert_eq!(claims.marshal_json().unwrap(), br#"{"n":3}"#);
}

#[test]
fn map_claims_set_expiry_and_access_key() {
    let mut claims = *jwt::new_map_claims();
    let expiry = SystemTime::now() + Duration::from_secs(90);
    claims.set_expiry(expiry);
    assert_eq!(claims.map_claims["exp"], expiry.duration_since(UNIX_EPOCH).unwrap().as_secs());
    claims.set_expiry(UNIX_EPOCH - Duration::from_secs(7));
    assert_eq!(claims.map_claims["exp"], -7);
    assert_eq!(
        flags(claims.valid()),
        base_claims::VALIDATION_ERROR_EXPIRED,
        "validation order: time claims first"
    );
    claims.map_claims.remove("exp");
    assert_eq!(claims.valid().unwrap_err().to_string(), "accessKey/sub missing");
    claims.set_access_key("AK");
    assert_eq!(
        (claims.map_claims["sub"].as_str(), claims.map_claims["accessKey"].as_str()),
        (Some("AK"), Some("AK"))
    );
    assert_eq!(
        claims.access_key, "",
        "the field is only filled by the parser, Valid checks the field"
    );
    assert!(claims.valid().is_err());
    claims.access_key = "AK".into();
    claims.valid().unwrap();
}

#[test]
fn map_claims_serialize_flattened_with_the_access_key_first() {
    let mut claims = *jwt::new_map_claims();
    claims.access_key = "AK".into();
    claims.set("exp", json!(5));
    let value = serde_json::to_value(&claims).unwrap();
    assert_eq!(value, json!({"accessKey": "AK", "exp": 5}));
    let back: jwt::MapClaims = serde_json::from_value(value).unwrap();
    assert_eq!(
        (back.access_key.as_str(), back.map_claims["exp"].as_i64()),
        ("AK", Some(5))
    );
}
