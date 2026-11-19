//! `jwt`: the HMAC-only fast verifier for session tokens (`ParseWithClaims`, `ParseWithStandardClaims`).
use crate::common::{b64, hs_sum, hs_token, now, token_with_header};
use s3lite_auth::jwt::{self, jwtgo};

const KEY: &[u8] = b"jwt-test-secret";

fn parse_with(token: &str, key: &'static [u8]) -> (anyhow::Result<()>, jwt::MapClaims) {
    let mut claims = *jwt::new_map_claims();
    let keyfn = move |_: &jwt::MapClaims| -> anyhow::Result<Vec<u8>> { Ok(key.to_vec()) };
    let with_claims = jwt::parse_with_claims(token, &mut claims, Some(&keyfn));
    (with_claims, claims)
}

fn parse(token: &str) -> anyhow::Result<()> {
    parse_with(token, KEY).0
}

fn flags(err: &anyhow::Error) -> u32 {
    err.downcast_ref::<jwtgo::ValidationError>()
        .expect("a ValidationError")
        .errors
}

fn claims_json(extra: &str) -> String {
    format!(r#"{{"accessKey":"AK","exp":{}{extra}}}"#, now() + 600)
}

#[test]
fn every_hmac_algorithm_verifies() {
    for alg in ["HS256", "HS384", "HS512"] {
        let token = hs_token(alg, &claims_json(r#","role":"admin""#), KEY);
        let (parse_result, claims) = parse_with(&token, KEY);
        parse_result.unwrap_or_else(|error| panic!("{alg}: {error}"));
        assert_eq!(claims.access_key, "AK", "{alg}");
        assert_eq!(claims.map_claims["role"], "admin");
    }
}

#[test]
fn a_token_signed_by_the_credentials_module_verifies() {
    let mut claims_map = serde_json::Map::new();
    claims_map.insert("exp".into(), serde_json::json!(now() + 60));
    let token = s3lite_auth::auth::jwt_sign_with_access_key("AKEY", &mut claims_map, "the-secret");
    let (parse_result, claims) = parse_with(&token, b"the-secret");
    parse_result.unwrap();
    assert_eq!(claims.access_key, "AKEY");
}

#[test]
fn the_sub_claim_is_the_fallback_access_key() {
    let token = hs_token("HS256", &format!(r#"{{"sub":"SUBJ","exp":{}}}"#, now() + 60), KEY);
    let (parse_result, claims) = parse_with(&token, KEY);
    parse_result.unwrap();
    assert_eq!(claims.access_key, "SUBJ");
}

#[test]
fn access_key_wins_over_sub_and_must_be_a_string() {
    let token = hs_token("HS256", r#"{"accessKey":"AK","sub":"SUBJ"}"#, KEY);
    assert_eq!(parse_with(&token, KEY).1.access_key, "AK");
    let token = hs_token("HS256", r#"{"accessKey":5,"sub":"SUBJ"}"#, KEY);
    assert_eq!(parse_with(&token, KEY).1.access_key, "SUBJ");
}

#[test]
fn missing_access_key_and_sub_is_a_claims_error() {
    let token = hs_token("HS256", r#"{"exp":4102444800}"#, KEY);
    let error = parse(&token).unwrap_err();
    assert_eq!(error.to_string(), "accessKey/sub missing");
    assert_eq!(flags(&error), jwtgo::VALIDATION_ERROR_CLAIMS_INVALID);
}

#[test]
fn no_key_function_is_unverifiable() {
    let token = hs_token("HS256", &claims_json(""), KEY);
    let mut claims = *jwt::new_map_claims();
    let error = jwt::parse_with_claims(&token, &mut claims, None).unwrap_err();
    assert_eq!(error.to_string(), "no Keyfunc was provided.");
    assert_eq!(flags(&error), jwtgo::VALIDATION_ERROR_UNVERIFIABLE);
}

#[test]
fn the_key_function_sees_the_decoded_claims_and_its_error_is_returned_as_is() {
    let token = hs_token("HS256", &claims_json(""), KEY);
    let mut claims = *jwt::new_map_claims();
    let keyfn = |map_claims: &jwt::MapClaims| -> anyhow::Result<Vec<u8>> { anyhow::bail!("no secret for {}", map_claims.access_key) };
    let error = jwt::parse_with_claims(&token, &mut claims, Some(&keyfn)).unwrap_err();
    assert_eq!(error.to_string(), "no secret for AK");
    assert!(error.downcast_ref::<jwtgo::ValidationError>().is_none());
}

#[test]
fn a_wrong_key_or_tampered_token_is_rejected() {
    let token = hs_token("HS256", &claims_json(""), KEY);
    assert_eq!(
        parse_with(&token, b"other-secret").0.unwrap_err().to_string(),
        "signature is invalid"
    );
    let (head, rest) = token.split_once('.').unwrap();
    let forged = format!(
        "{head}.{}.{}",
        b64(br#"{"accessKey":"ROOT"}"#),
        rest.split_once('.').unwrap().1
    );
    assert_eq!(parse(&forged).unwrap_err().to_string(), "signature is invalid");
    let mut bytes = token.clone().into_bytes();
    let at = bytes.len() - 5;
    bytes[at] = if bytes[at] == b'A' { b'B' } else { b'A' };
    assert!(parse(&String::from_utf8(bytes).unwrap()).is_err());
}

#[test]
fn an_algorithm_mismatch_between_header_and_mac_is_rejected() {
    let header = r#"{"alg":"HS512","typ":"JWT"}"#;
    let token = token_with_header("HS256", header, &claims_json(""), KEY);
    assert_eq!(parse(&token).unwrap_err().to_string(), "signature is invalid");
}

#[test]
fn time_claims_are_validated_after_the_signature() {
    let cases = [
        (
            format!(r#"{{"accessKey":"AK","exp":{}}}"#, now() - 10),
            jwtgo::VALIDATION_ERROR_EXPIRED,
            "Token is expired",
        ),
        (
            format!(r#"{{"accessKey":"AK","iat":{}}}"#, now() + 3600),
            jwtgo::VALIDATION_ERROR_ISSUED_AT,
            "Token used before issued",
        ),
        (
            format!(r#"{{"accessKey":"AK","nbf":{}}}"#, now() + 3600),
            jwtgo::VALIDATION_ERROR_NOT_VALID_YET,
            "Token is not valid yet",
        ),
    ];
    for (payload, flag, text) in cases {
        let error = parse(&hs_token("HS384", &payload, KEY)).unwrap_err();
        assert_eq!((flags(&error), error.to_string().as_str()), (flag, text));
    }
}

#[test]
fn malformed_tokens_are_classified() {
    for token in ["", "abc", "a.b", "a.b.c.d"] {
        assert_eq!(parse(token).unwrap_err().to_string(), "signature is invalid", "{token:?}");
    }
    let good = hs_token("HS256", &claims_json(""), KEY);
    let signal = good.rsplit_once('.').unwrap().1;
    let bad_inputs = [
        format!("!!!.{}.{signal}", b64(b"{}")),                          // header is not base64
        format!("{}.{}.{signal}", b64(b"not json"), b64(b"{}")),         // header is not JSON
        format!("{}.{}.{signal}", b64(br#"{"typ":"JWT"}"#), b64(b"{}")), // header without alg
        format!("{}.!!!.{signal}", b64(br#"{"alg":"HS256"}"#)),          // payload is not base64
        format!("{}.{}.{signal}", b64(br#"{"alg":"HS256"}"#), b64(b"[1,2]")), // payload is not an object
        format!("{}.{}.{signal}", b64(br#"{"alg":"HS256"}"#), b64(b"nope")), // payload is not JSON
    ];
    for token in bad_inputs {
        let error = parse(&token).unwrap_err();
        assert_eq!(flags(&error), jwtgo::VALIDATION_ERROR_MALFORMED, "{token}: {error}");
    }
}

#[test]
fn a_signature_that_is_not_base64_is_an_error() {
    let token = hs_token("HS256", &claims_json(""), KEY);
    let broken = format!("{}.@@@", token.rsplit_once('.').unwrap().0);
    assert!(parse(&broken).is_err());
}

#[test]
fn unknown_algorithms_are_unverifiable() {
    for alg in ["RS256", "none", "HS999"] {
        let header = format!(r#"{{"alg":"{alg}"}}"#);
        let token = token_with_header("HS256", &header, &claims_json(""), KEY);
        let error = parse(&token).unwrap_err();
        assert_eq!(error.to_string(), format!("signing method ({alg}) is unavailable."));
        assert_eq!(flags(&error), jwtgo::VALIDATION_ERROR_UNVERIFIABLE);
    }
}

#[test]
fn oversized_tokens_are_truncated_and_fail() {
    let padding = format!(r#","pad":"{}""#, "x".repeat(70_000));
    let token = hs_token("HS256", &claims_json(&padding), KEY);
    assert!(token.len() > jwt::BASE64_BUFFER_SIZE);
    assert_eq!(parse(&token).unwrap_err().to_string(), "signature is invalid");
}

#[test]
fn base64_decode_bytes_checks_the_buffer_size() {
    let mut buffer = [0u8; 8];
    assert_eq!(jwt::base64_decode_bytes(b"aGVsbG8", &mut buffer).unwrap(), 5);
    assert_eq!(&buffer[..5], b"hello");
    assert!(
        jwt::base64_decode_bytes(b"aGVsbG8=", &mut buffer).is_err(),
        "padding is not accepted"
    );
    let mut small = [0u8; 2];
    assert!(jwt::base64_decode_bytes(b"aGVsbG8", &mut small).is_err());
}

#[test]
fn parse_unverified_does_not_check_the_signature() {
    let token = hs_token("HS256", &claims_json(""), b"another key");
    let mut claims = *jwt::new_map_claims();
    let mut buffer = vec![0u8; 4096];
    let signer = jwt::parse_unverified_map_claims(token.as_bytes(), &mut claims, &mut buffer).unwrap();
    assert_eq!(signer.name, "HS256");
    assert_eq!(claims.map_claims["accessKey"], "AK");
    assert!(jwt::parse_unverified_map_claims(b"x.y", &mut claims, &mut buffer).is_err());
}

#[test]
fn standard_claims_verify_and_fill_the_fields() {
    let payload = format!(
        r#"{{"accessKey":"AK","sub":"S","aud":"A","iss":"I","jti":"X","exp":{},"iat":1,"nbf":1}}"#,
        now() + 60
    );
    let token = hs_token("HS512", &payload, KEY);
    let mut standard_claims = *jwt::new_standard_claims();
    jwt::parse_with_standard_claims(&token, &mut standard_claims, Some(KEY)).unwrap();
    assert_eq!((standard_claims.access_key.as_str(), standard_claims.standard_claims.subject.as_str()), ("AK", "S"));
    assert_eq!(
        (standard_claims.standard_claims.audience.as_str(), standard_claims.standard_claims.issuer.as_str()),
        ("A", "I")
    );
    assert_eq!((standard_claims.standard_claims.issued_at, standard_claims.standard_claims.not_before), (1, 1));
}

#[test]
fn standard_claims_need_a_key_and_a_valid_signature() {
    let token = hs_token("HS256", &claims_json(""), KEY);
    let mut standard_claims = *jwt::new_standard_claims();
    let error = jwt::parse_with_standard_claims(&token, &mut standard_claims, None).unwrap_err();
    assert_eq!(
        (error.to_string().as_str(), flags(&error)),
        ("no key was provided.", jwtgo::VALIDATION_ERROR_UNVERIFIABLE)
    );
    let error = jwt::parse_with_standard_claims(&token, &mut standard_claims, Some(b"wrong")).unwrap_err();
    assert_eq!(error.to_string(), "signature is invalid");
    assert!(jwt::parse_with_standard_claims("a.b", &mut standard_claims, Some(KEY)).is_err());
}

#[test]
fn unverified_standard_claims_need_a_token_of_three_segments() {
    let mut standard_claims = *jwt::new_standard_claims();
    let mut buffer = [0u8; 256];
    assert!(jwt::parse_unverified_standard_claims(b"only.two", &mut standard_claims, &mut buffer).is_err());
    let token = hs_token("HS256", &claims_json(""), KEY);
    let signer = jwt::parse_unverified_standard_claims(token.as_bytes(), &mut standard_claims, &mut buffer).unwrap();
    assert_eq!(signer.name, "HS256");
    assert_eq!(standard_claims.access_key, "AK");
}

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
        ("accessKey/sub missing", jwtgo::VALIDATION_ERROR_CLAIMS_INVALID)
    );
    let token = hs_token("HS256", &format!(r#"{{"sub":"S","exp":{}}}"#, now() - 5), KEY);
    let error = jwt::parse_with_standard_claims(&token, &mut standard_claims, Some(KEY)).unwrap_err();
    assert_eq!(flags(&error), jwtgo::VALIDATION_ERROR_EXPIRED);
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
            (text, jwtgo::VALIDATION_ERROR_MALFORMED),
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
    assert_eq!(flags(&error), jwtgo::VALIDATION_ERROR_UNVERIFIABLE);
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
