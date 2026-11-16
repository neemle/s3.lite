//! `jwt`: claims types, the `jwtgo` / `jsonparser` stand-ins and the HMAC building blocks.
use crate::common::now;
use s3lite_auth::jwt::{self, jsonparser, jwtgo};
use serde_json::json;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn flags(r: anyhow::Result<()>) -> u32 {
    r.unwrap_err().downcast_ref::<jwtgo::ValidationError>().unwrap().Errors
}

#[test]
fn validation_error_display_prefers_inner_then_text() {
    let e = jwtgo::ValidationError {
        Inner: Some("inner".into()),
        Errors: 1,
        text: "text".into(),
    };
    assert_eq!(e.to_string(), "inner");
    let e = jwtgo::NewValidationError("only text", jwtgo::ValidationErrorId);
    assert_eq!((e.to_string().as_str(), e.Errors), ("only text", 1 << 8));
    let e = jwtgo::NewValidationError("", 0);
    assert_eq!(e.to_string(), "token is invalid");
}

#[test]
fn validation_flag_values_are_the_go_bit_positions() {
    let all = [
        jwtgo::ValidationErrorMalformed,
        jwtgo::ValidationErrorUnverifiable,
        jwtgo::ValidationErrorSignatureInvalid,
        jwtgo::ValidationErrorAudience,
        jwtgo::ValidationErrorExpired,
        jwtgo::ValidationErrorIssuedAt,
        jwtgo::ValidationErrorIssuer,
        jwtgo::ValidationErrorNotValidYet,
        jwtgo::ValidationErrorId,
        jwtgo::ValidationErrorClaimsInvalid,
    ];
    for (i, f) in all.iter().enumerate() {
        assert_eq!(*f, 1 << i);
    }
}

#[test]
fn jwtgo_standard_claims_valid_reports_the_time_flags() {
    let n = now();
    let ok = jwtgo::StandardClaims {
        ExpiresAt: n + 60,
        IssuedAt: n - 60,
        NotBefore: n - 60,
        ..Default::default()
    };
    ok.Valid().unwrap();
    jwtgo::StandardClaims::default().Valid().unwrap();
    let expired = jwtgo::StandardClaims {
        ExpiresAt: n - 60,
        ..Default::default()
    };
    let e = expired.Valid().unwrap_err();
    assert_eq!(e.to_string(), "Token is expired");
    assert_eq!(flags(expired.Valid()), jwtgo::ValidationErrorExpired);
}

#[test]
fn jwtgo_standard_claims_valid_reports_issued_at_and_not_before() {
    let n = now();
    let early = jwtgo::StandardClaims {
        IssuedAt: n + 600,
        ..Default::default()
    };
    assert_eq!(flags(early.Valid()), jwtgo::ValidationErrorIssuedAt);
    let not_yet = jwtgo::StandardClaims {
        NotBefore: n + 600,
        ..Default::default()
    };
    assert_eq!(flags(not_yet.Valid()), jwtgo::ValidationErrorNotValidYet);
    let all = jwtgo::StandardClaims {
        ExpiresAt: n - 60,
        IssuedAt: n + 600,
        NotBefore: n + 600,
        ..Default::default()
    };
    let f = flags(all.Valid());
    assert_eq!(
        f,
        jwtgo::ValidationErrorExpired | jwtgo::ValidationErrorIssuedAt | jwtgo::ValidationErrorNotValidYet
    );
    assert_eq!(
        all.Valid().unwrap_err().to_string(),
        "Token is expired",
        "expiry is reported first"
    );
}

#[test]
fn jwtgo_map_claims_valid_reads_numeric_claims_only() {
    let n = now();
    let valid = |v: serde_json::Value| jwtgo::MapClaimsValid(v.as_object().unwrap());
    valid(json!({})).unwrap();
    valid(json!({"exp": n + 60, "iat": n - 1, "nbf": n - 1})).unwrap();
    valid(json!({"exp": "not a number", "iat": "x", "nbf": null})).unwrap();
    valid(json!({"exp": (n + 60) as f64 + 0.5})).unwrap();
    assert_eq!(flags(valid(json!({"exp": n - 1}))), jwtgo::ValidationErrorExpired);
    assert_eq!(flags(valid(json!({"iat": n + 100}))), jwtgo::ValidationErrorIssuedAt);
    assert_eq!(flags(valid(json!({"nbf": n + 100}))), jwtgo::ValidationErrorNotValidYet);
}

#[test]
fn jwtgo_signature_error_text() {
    assert_eq!(jwtgo::ErrSignatureInvalid().to_string(), "signature is invalid");
}

#[test]
fn jsonparser_get_returns_raw_values() {
    let doc = r#"{"s":"text \u00e9","n":12,"o":{"a":1},"a":[1,2],"b":true,"z":null}"#.as_bytes();
    assert_eq!(jsonparser::Get(doc, "s").unwrap().0, "text \u{e9}".as_bytes());
    let (raw, t, _) = jsonparser::Get(doc, "n").unwrap();
    assert_eq!((raw.as_slice(), t), (&b"12"[..], jsonparser::ValueType::Number));
    assert_eq!(jsonparser::Get(doc, "o").unwrap().1, jsonparser::ValueType::Object);
    assert_eq!(jsonparser::Get(doc, "a").unwrap().0, b"[1,2]");
    assert_eq!(jsonparser::Get(doc, "b").unwrap().1, jsonparser::ValueType::Boolean);
    assert_eq!(jsonparser::Get(doc, "z").unwrap().1, jsonparser::ValueType::Null);
    assert_eq!(jsonparser::Get(doc, "s").unwrap().1, jsonparser::ValueType::String);
    assert!(jsonparser::Get(doc, "missing").is_err());
    assert!(jsonparser::Get(b"{", "s").is_err());
}

#[test]
fn jsonparser_object_each_visits_members_in_document_order() {
    let mut seen = Vec::new();
    jsonparser::ObjectEach(br#"{"b":"x","a":2}"#, |k, v, t, _| {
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
    assert!(jsonparser::ObjectEach(b"[1]", noop)
        .unwrap_err()
        .to_string()
        .contains("not an object"));
    assert!(jsonparser::ObjectEach(b"{", noop).is_err());
    let fail = |_: &[u8], _: &[u8], _: jsonparser::ValueType, _: usize| anyhow::bail!("callback says no");
    assert_eq!(
        jsonparser::ObjectEach(br#"{"a":1}"#, fail).unwrap_err().to_string(),
        "callback says no"
    );
}

#[test]
fn jsonparser_scalar_parsers() {
    assert_eq!(jsonparser::ParseString(b"abc").unwrap(), "abc");
    assert!(jsonparser::ParseString(&[0xff, 0xfe]).is_err());
    assert_eq!(jsonparser::ParseInt(b"-42").unwrap(), -42);
    assert!(jsonparser::ParseInt(b"4.2").is_err());
    assert!(jsonparser::ParseInt(&[0xff]).is_err());
}

#[test]
fn init_registers_the_three_hmac_signers_once() {
    jwt::init();
    jwt::init();
    let names: Vec<&str> = jwt::hmacSigners
        .get()
        .unwrap()
        .iter()
        .map(|s| s.Name.as_str())
        .collect();
    assert_eq!(names, ["HS256", "HS384", "HS512"]);
    let buf = jwt::base64BufPool.get().unwrap().Get();
    assert_eq!(buf.len(), jwt::base64BufferSize);
    assert_eq!(jwt::base64BufferSize, 65536);
}

#[test]
fn standard_claims_setters_and_validation() {
    let mut c = *jwt::NewStandardClaims();
    c.SetIssuer("issuer");
    c.SetAudience("aud");
    assert_eq!(
        (c.StandardClaims.Issuer.as_str(), c.StandardClaims.Audience.as_str()),
        ("issuer", "aud")
    );
    assert_eq!(c.Valid().unwrap_err().to_string(), "accessKey/sub missing");
    c.SetAccessKey("AK");
    assert_eq!((c.AccessKey.as_str(), c.StandardClaims.Subject.as_str()), ("AK", "AK"));
    c.Valid().unwrap();
    let mut only_sub = *jwt::NewStandardClaims();
    only_sub.StandardClaims.Subject = "S".into();
    only_sub.Valid().unwrap();
    let t = SystemTime::now() + Duration::from_secs(60);
    c.SetExpiry(t);
    assert_eq!(
        c.StandardClaims.ExpiresAt,
        t.duration_since(UNIX_EPOCH).unwrap().as_secs() as i64
    );
    c.Valid().unwrap();
    c.SetExpiry(UNIX_EPOCH - Duration::from_secs(5));
    assert_eq!(c.StandardClaims.ExpiresAt, -5);
    assert_eq!(flags(c.Valid()), jwtgo::ValidationErrorExpired);
}

#[test]
fn standard_claims_serialize_with_the_wire_names() {
    let mut c = *jwt::NewStandardClaims();
    c.SetAccessKey("AK");
    c.SetIssuer("iss");
    let v = serde_json::to_value(&c).unwrap();
    assert_eq!(v["accessKey"], "AK");
    assert_eq!((v["sub"].as_str(), v["iss"].as_str()), (Some("AK"), Some("iss")));
    assert_eq!(v["exp"], 0);
    let back: jwt::StandardClaims = serde_json::from_value(v).unwrap();
    assert_eq!(back.AccessKey, "AK");
}

#[test]
fn map_claims_accessors() {
    let mut c = *jwt::NewMapClaims();
    assert_eq!(jwt::MapClaims::GetAccessKey(None), "");
    assert_eq!(jwt::MapClaims::GetAccessKey(Some(&c)), "");
    c.Set("k", json!("v"));
    c.Set("n", json!(3));
    assert_eq!(c.Lookup("k"), ("v".to_string(), true));
    assert_eq!(
        c.Lookup("n"),
        (String::new(), false),
        "non-string values are reported as not found"
    );
    assert_eq!(c.Lookup("absent"), (String::new(), false));
    c.Delete("k");
    assert_eq!(c.Lookup("k"), (String::new(), false));
    assert_eq!(c.Map().len(), 1);
    assert_eq!(c.MarshalJSON().unwrap(), br#"{"n":3}"#);
}

#[test]
fn map_claims_set_expiry_and_access_key() {
    let mut c = *jwt::NewMapClaims();
    let t = SystemTime::now() + Duration::from_secs(90);
    c.SetExpiry(t);
    assert_eq!(c.MapClaims["exp"], t.duration_since(UNIX_EPOCH).unwrap().as_secs());
    c.SetExpiry(UNIX_EPOCH - Duration::from_secs(7));
    assert_eq!(c.MapClaims["exp"], -7);
    assert_eq!(
        flags(c.Valid()),
        jwtgo::ValidationErrorExpired,
        "validation order: time claims first"
    );
    c.MapClaims.remove("exp");
    assert_eq!(c.Valid().unwrap_err().to_string(), "accessKey/sub missing");
    c.SetAccessKey("AK");
    assert_eq!(
        (c.MapClaims["sub"].as_str(), c.MapClaims["accessKey"].as_str()),
        (Some("AK"), Some("AK"))
    );
    assert_eq!(
        c.AccessKey, "",
        "the field is only filled by the parser, Valid checks the field"
    );
    assert!(c.Valid().is_err());
    c.AccessKey = "AK".into();
    c.Valid().unwrap();
}

#[test]
fn map_claims_serialize_flattened_with_the_access_key_first() {
    let mut c = *jwt::NewMapClaims();
    c.AccessKey = "AK".into();
    c.Set("exp", json!(5));
    let v = serde_json::to_value(&c).unwrap();
    assert_eq!(v, json!({"accessKey": "AK", "exp": 5}));
    let back: jwt::MapClaims = serde_json::from_value(v).unwrap();
    assert_eq!(
        (back.AccessKey.as_str(), back.MapClaims["exp"].as_i64()),
        ("AK", Some(5))
    );
}
