//! `jwt`: claims types, the `jwtgo` / `jsonparser` stand-ins and the HMAC building blocks.
use crate::common::now;
use s3lite_auth::jwt::{self, jsonparser, jwtgo};
use serde_json::json;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn flags(r: anyhow::Result<()>) -> u32 {
    r.unwrap_err().downcast_ref::<jwtgo::ValidationError>().unwrap().errors
}

#[test]
fn validation_error_display_prefers_inner_then_text() {
    let e = jwtgo::ValidationError {
        inner: Some("inner".into()),
        errors: 1,
        text: "text".into(),
    };
    assert_eq!(e.to_string(), "inner");
    let e = jwtgo::new_validation_error("only text", jwtgo::VALIDATION_ERROR_ID);
    assert_eq!((e.to_string().as_str(), e.errors), ("only text", 1 << 8));
    let e = jwtgo::new_validation_error("", 0);
    assert_eq!(e.to_string(), "token is invalid");
}

#[test]
fn validation_flag_values_are_the_go_bit_positions() {
    let all = [
        jwtgo::VALIDATION_ERROR_MALFORMED,
        jwtgo::VALIDATION_ERROR_UNVERIFIABLE,
        jwtgo::VALIDATION_ERROR_SIGNATURE_INVALID,
        jwtgo::VALIDATION_ERROR_AUDIENCE,
        jwtgo::VALIDATION_ERROR_EXPIRED,
        jwtgo::VALIDATION_ERROR_ISSUED_AT,
        jwtgo::VALIDATION_ERROR_ISSUER,
        jwtgo::VALIDATION_ERROR_NOT_VALID_YET,
        jwtgo::VALIDATION_ERROR_ID,
        jwtgo::VALIDATION_ERROR_CLAIMS_INVALID,
    ];
    for (i, f) in all.iter().enumerate() {
        assert_eq!(*f, 1 << i);
    }
}

#[test]
fn jwtgo_standard_claims_valid_reports_the_time_flags() {
    let n = now();
    let ok = jwtgo::StandardClaims {
        expires_at: n + 60,
        issued_at: n - 60,
        not_before: n - 60,
        ..Default::default()
    };
    ok.valid().unwrap();
    jwtgo::StandardClaims::default().valid().unwrap();
    let expired = jwtgo::StandardClaims {
        expires_at: n - 60,
        ..Default::default()
    };
    let e = expired.valid().unwrap_err();
    assert_eq!(e.to_string(), "Token is expired");
    assert_eq!(flags(expired.valid()), jwtgo::VALIDATION_ERROR_EXPIRED);
}

#[test]
fn jwtgo_standard_claims_valid_reports_issued_at_and_not_before() {
    let n = now();
    let early = jwtgo::StandardClaims {
        issued_at: n + 600,
        ..Default::default()
    };
    assert_eq!(flags(early.valid()), jwtgo::VALIDATION_ERROR_ISSUED_AT);
    let not_yet = jwtgo::StandardClaims {
        not_before: n + 600,
        ..Default::default()
    };
    assert_eq!(flags(not_yet.valid()), jwtgo::VALIDATION_ERROR_NOT_VALID_YET);
    let all = jwtgo::StandardClaims {
        expires_at: n - 60,
        issued_at: n + 600,
        not_before: n + 600,
        ..Default::default()
    };
    let f = flags(all.valid());
    assert_eq!(
        f,
        jwtgo::VALIDATION_ERROR_EXPIRED | jwtgo::VALIDATION_ERROR_ISSUED_AT | jwtgo::VALIDATION_ERROR_NOT_VALID_YET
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
    let valid = |v: serde_json::Value| jwtgo::map_claims_valid(v.as_object().unwrap());
    valid(json!({})).unwrap();
    valid(json!({"exp": n + 60, "iat": n - 1, "nbf": n - 1})).unwrap();
    valid(json!({"exp": "not a number", "iat": "x", "nbf": null})).unwrap();
    valid(json!({"exp": (n + 60) as f64 + 0.5})).unwrap();
    assert_eq!(flags(valid(json!({"exp": n - 1}))), jwtgo::VALIDATION_ERROR_EXPIRED);
    assert_eq!(flags(valid(json!({"iat": n + 100}))), jwtgo::VALIDATION_ERROR_ISSUED_AT);
    assert_eq!(flags(valid(json!({"nbf": n + 100}))), jwtgo::VALIDATION_ERROR_NOT_VALID_YET);
}

#[test]
fn jwtgo_signature_error_text() {
    assert_eq!(jwtgo::err_signature_invalid().to_string(), "signature is invalid");
}

#[test]
fn jsonparser_get_returns_raw_values() {
    let doc = r#"{"s":"text \u00e9","n":12,"o":{"a":1},"a":[1,2],"b":true,"z":null}"#.as_bytes();
    assert_eq!(jsonparser::get_value(doc, "s").unwrap().0, "text \u{e9}".as_bytes());
    let (raw, t, _) = jsonparser::get_value(doc, "n").unwrap();
    assert_eq!((raw.as_slice(), t), (&b"12"[..], jsonparser::ValueType::Number));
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
    jsonparser::object_each(br#"{"b":"x","a":2}"#, |k, v, t, _| {
        seen.push((
            String::from_utf8(k.to_vec()).unwrap(),
            String::from_utf8(v.to_vec()).unwrap(),
            t,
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
fn init_registers_the_three_hmac_signers_once() {
    jwt::init();
    jwt::init();
    let names: Vec<&str> = jwt::HMAC_SIGNERS
        .get()
        .unwrap()
        .iter()
        .map(|s| s.name.as_str())
        .collect();
    assert_eq!(names, ["HS256", "HS384", "HS512"]);
    let buffer = jwt::BASE64_BUF_POOL.get().unwrap().get_value();
    assert_eq!(buffer.len(), jwt::BASE64_BUFFER_SIZE);
    assert_eq!(jwt::BASE64_BUFFER_SIZE, 65536);
}

#[test]
fn standard_claims_setters_and_validation() {
    let mut c = *jwt::new_standard_claims();
    c.set_issuer("issuer");
    c.set_audience("aud");
    assert_eq!(
        (c.standard_claims.issuer.as_str(), c.standard_claims.audience.as_str()),
        ("issuer", "aud")
    );
    assert_eq!(c.valid().unwrap_err().to_string(), "accessKey/sub missing");
    c.set_access_key("AK");
    assert_eq!((c.access_key.as_str(), c.standard_claims.subject.as_str()), ("AK", "AK"));
    c.valid().unwrap();
    let mut only_sub = *jwt::new_standard_claims();
    only_sub.standard_claims.subject = "S".into();
    only_sub.valid().unwrap();
    let t = SystemTime::now() + Duration::from_secs(60);
    c.set_expiry(t);
    assert_eq!(
        c.standard_claims.expires_at,
        t.duration_since(UNIX_EPOCH).unwrap().as_secs() as i64
    );
    c.valid().unwrap();
    c.set_expiry(UNIX_EPOCH - Duration::from_secs(5));
    assert_eq!(c.standard_claims.expires_at, -5);
    assert_eq!(flags(c.valid()), jwtgo::VALIDATION_ERROR_EXPIRED);
}

#[test]
fn standard_claims_serialize_with_the_wire_names() {
    let mut c = *jwt::new_standard_claims();
    c.set_access_key("AK");
    c.set_issuer("iss");
    let v = serde_json::to_value(&c).unwrap();
    assert_eq!(v["accessKey"], "AK");
    assert_eq!((v["sub"].as_str(), v["iss"].as_str()), (Some("AK"), Some("iss")));
    assert_eq!(v["exp"], 0);
    let back: jwt::StandardClaims = serde_json::from_value(v).unwrap();
    assert_eq!(back.access_key, "AK");
}

#[test]
fn map_claims_accessors() {
    let mut c = *jwt::new_map_claims();
    assert_eq!(jwt::MapClaims::get_access_key(None), "");
    assert_eq!(jwt::MapClaims::get_access_key(Some(&c)), "");
    c.set("k", json!("v"));
    c.set("n", json!(3));
    assert_eq!(c.lookup("k"), ("v".to_string(), true));
    assert_eq!(
        c.lookup("n"),
        (String::new(), false),
        "non-string values are reported as not found"
    );
    assert_eq!(c.lookup("absent"), (String::new(), false));
    c.delete("k");
    assert_eq!(c.lookup("k"), (String::new(), false));
    assert_eq!(c.map().len(), 1);
    assert_eq!(c.marshal_json().unwrap(), br#"{"n":3}"#);
}

#[test]
fn map_claims_set_expiry_and_access_key() {
    let mut c = *jwt::new_map_claims();
    let t = SystemTime::now() + Duration::from_secs(90);
    c.set_expiry(t);
    assert_eq!(c.map_claims["exp"], t.duration_since(UNIX_EPOCH).unwrap().as_secs());
    c.set_expiry(UNIX_EPOCH - Duration::from_secs(7));
    assert_eq!(c.map_claims["exp"], -7);
    assert_eq!(
        flags(c.valid()),
        jwtgo::VALIDATION_ERROR_EXPIRED,
        "validation order: time claims first"
    );
    c.map_claims.remove("exp");
    assert_eq!(c.valid().unwrap_err().to_string(), "accessKey/sub missing");
    c.set_access_key("AK");
    assert_eq!(
        (c.map_claims["sub"].as_str(), c.map_claims["accessKey"].as_str()),
        (Some("AK"), Some("AK"))
    );
    assert_eq!(
        c.access_key, "",
        "the field is only filled by the parser, Valid checks the field"
    );
    assert!(c.valid().is_err());
    c.access_key = "AK".into();
    c.valid().unwrap();
}

#[test]
fn map_claims_serialize_flattened_with_the_access_key_first() {
    let mut c = *jwt::new_map_claims();
    c.access_key = "AK".into();
    c.set("exp", json!(5));
    let v = serde_json::to_value(&c).unwrap();
    assert_eq!(v, json!({"accessKey": "AK", "exp": 5}));
    let back: jwt::MapClaims = serde_json::from_value(v).unwrap();
    assert_eq!(
        (back.access_key.as_str(), back.map_claims["exp"].as_i64()),
        ("AK", Some(5))
    );
}
