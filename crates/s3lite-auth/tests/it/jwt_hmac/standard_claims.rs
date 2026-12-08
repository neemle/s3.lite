use crate::common::{hs_sum, hs_token, now, token_with_header};
use s3lite_auth::jwt;
use s3lite_auth::jwt::base_claims;
use crate::jwt_hmac::constants::KEY;
use crate::jwt_hmac::claims_key::{claims_json, flags, parse};

#[test]
fn a_standard_claims_token_whose_signature_is_not_base64_is_rejected() {
    let token = hs_token("HS256", &claims_json(""), KEY);
    let (signed_part, _) = token.rsplit_once('.').unwrap();
    let mut standard_claims = *jwt::new_standard_claims();
    let error = jwt::parse_with_standard_claims(&format!("{signed_part}.!!!"), &mut standard_claims, Some(KEY)).unwrap_err();
    assert!(error.to_string().contains("Invalid symbol"), "{error}");
}

#[test]
fn standard_claims_report_missing_subject_expiry_and_bad_types() {
    let mut standard_claims = *jwt::new_standard_claims();
    let token = hs_token("HS256", r#"{"exp":4102444800}"#, KEY);
    let error = jwt::parse_with_standard_claims(&token, &mut standard_claims, Some(KEY)).unwrap_err();
    assert_eq!(
        (error.to_string().as_str(), flags(&error)),
        ("accessKey/sub missing", base_claims::VALIDATION_ERROR_CLAIMS_INVALID)
    );
    let token = hs_token("HS256", &format!(r#"{{"sub":"S","exp":{}}}"#, now() - 5), KEY);
    let error = jwt::parse_with_standard_claims(&token, &mut standard_claims, Some(KEY)).unwrap_err();
    assert_eq!(flags(&error), base_claims::VALIDATION_ERROR_EXPIRED);
    for (payload, text) in [
        (r#"{"accessKey":1}"#, "accessKey: Expected string"),
        (r#"{"aud":1}"#, "aud: Expected string"),
        (r#"{"exp":"1"}"#, "exp: Expected number"),
        (r#"{"iat":"1"}"#, "exp: Expected number"), // the original reports "exp" for a malformed "iat"
        (r#"{"iss":1}"#, "iss: Expected string"),
        (r#"{"nbf":"1"}"#, "nbf: Expected number"),
        (r#"{"sub":1}"#, "sub: Expected string"),
    ] {
        let error = jwt::parse_with_standard_claims(&hs_token("HS256", payload, KEY), &mut standard_claims, Some(KEY)).unwrap_err();
        assert_eq!(
            (error.to_string().as_str(), flags(&error)),
            (text, base_claims::VALIDATION_ERROR_MALFORMED),
            "{payload}"
        );
    }
}

#[test]
fn standard_claims_ignore_unknown_members_and_reject_non_objects() {
    let mut standard_claims = *jwt::new_standard_claims();
    standard_claims.unmarshal_json(br#"{"unknown":[1,2],"sub":"S"}"#).unwrap();
    assert_eq!(standard_claims.standard_claims.subject, "S");
    assert!(standard_claims.unmarshal_json(b"[]").is_err());
    assert!(standard_claims.unmarshal_json(b"{").is_err());
}

#[test]
fn standard_claims_unverified_parse_and_unknown_algorithm() {
    let token = hs_token("HS384", &claims_json(""), b"anything");
    let mut standard_claims = *jwt::new_standard_claims();
    let mut buffer = vec![0u8; 4096];
    let signer = jwt::parse_unverified_standard_claims(token.as_bytes(), &mut standard_claims, &mut buffer).unwrap();
    assert_eq!(signer.name, "HS384");
    let token = token_with_header("HS256", r#"{"alg":"ES256"}"#, "{}", KEY);
    let error = jwt::parse_with_standard_claims(&token, &mut standard_claims, Some(KEY)).unwrap_err();
    assert_eq!(flags(&error), base_claims::VALIDATION_ERROR_UNVERIFIABLE);
}

#[test]
fn parsing_is_safe_from_many_threads() {
    let token = hs_token("HS256", &claims_json(""), KEY);
    let handles: Vec<_> = (0..8)
        .map(|_| {
            let token = token.clone();
            std::thread::spawn(move || (0..50).all(|_| parse(&token).is_ok()))
        })
        .collect();
    for join_handle in handles {
        assert!(join_handle.join().unwrap());
    }
}

#[test]
fn a_panicking_key_function_leaves_the_parser_usable() {
    let token = hs_token("HS256", &claims_json(""), KEY);
    let mut claims = *jwt::new_map_claims();
    let boom = |_: &jwt::MapClaims| -> anyhow::Result<Vec<u8>> { panic!("key lookup exploded") };
    let caught = s3lite_testkit::catch_panic(|| jwt::parse_with_claims(&token, &mut claims, Some(&boom)));
    assert_eq!(caught.unwrap_err(), "key lookup exploded");
    for _ in 0..4 {
        parse(&token).expect("later parses are unaffected, the pool hands out fresh buffers");
    }
    assert_eq!(hs_sum("HS256", KEY, b"x").len(), 32);
}
