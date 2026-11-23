use s3lite_auth::jwt_v4 as jwt;
use crate::common::{b64, hs_token, now, parse_text, token_with_header};
use s3lite_auth::jwt_v4::{Claims, MapClaims, Parser, SigningMethod, Token};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;
use crate::v4_parser::constants::KEY;
use crate::v4_parser::key_claims::{flags, key_fn, parse, parse_with, signed};
use crate::v4_parser::test_claims::TestClaims;

#[test]
fn the_algorithm_header_must_name_a_registered_method() {
    for (header, text) in [
        (r#"{"typ":"JWT"}"#, "signing method (alg) is unspecified."),
        (r#"{"alg":5}"#, "signing method (alg) is unspecified."),
        (r#"{"alg":"nope"}"#, "signing method (alg) is unavailable."),
        (r#"{"alg":"none"}"#, "signing method (alg) is unavailable."),
    ] {
        let token = token_with_header("HS256", header, "{}", KEY);
        let error = parse(&token).unwrap_err();
        assert_eq!(
            (flags(&error), error.to_string().as_str()),
            (jwt::VALIDATION_ERROR_UNVERIFIABLE, text),
            "{header}"
        );
    }
}

#[test]
fn unverified_parsing_returns_the_segments_without_checking_anything() {
    let token = hs_token("HS512", r#"{"sub":"z"}"#, b"some other key");
    let mut claims = TestClaims::default();
    let (parsed, parts) = Parser::default().parse_unverified(&token, &mut claims).unwrap();
    assert_eq!(claims.sub, "z");
    assert_eq!(parts.join("."), token);
    assert!(!parsed.valid && parsed.signature.is_empty());
    assert_eq!(parsed.method.alg(), "HS512");
    let mut target = MapClaims::new();
    assert!(Parser::default().parse_unverified("x", &mut target).is_err());
    assert!(Parser::default()
        .parse_unverified(&format!("{}.{}.", b64(br#"{"alg":"HS256"}"#), ""), &mut claims)
        .is_err());
}

#[test]
fn map_claims_parse_through_the_generic_entry_point() {
    let token = hs_token(
        "HS256",
        &format!(r#"{{"iss":"me","aud":"you","exp":{}}}"#, now() + 60),
        KEY,
    );
    let mut claims = MapClaims::new();
    let parsed = Parser::default().parse_with_claims(&token, &mut claims, |_| Ok(KEY.to_vec())).unwrap();
    assert!(parsed.valid);
    assert_eq!((claims["iss"].as_str(), claims["aud"].as_str()), (Some("me"), Some("you")));
    let expired = hs_token("HS256", &format!(r#"{{"exp":{}}}"#, now() - 60), KEY);
    let error = Parser::default().parse_with_claims(&expired, &mut claims, |_| Ok(KEY.to_vec())).unwrap_err();
    assert_eq!(flags(&error), jwt::VALIDATION_ERROR_EXPIRED);
}

#[test]
fn asymmetric_tokens_round_trip_through_the_parser() {
    let rsa = crate::keys::rsa_a();
    let token = jwt::new(&*jwt::get_signing_method("RS256").unwrap())
        .signed_string(rsa.clone())
        .unwrap();
    let public = jwt::PublicKey::Rsa(rsa::RsaPublicKey::from(rsa));
    let (parsed, _) = parse_text(&token, |_| Ok(public.clone())).unwrap();
    assert!(parsed.valid);
    let other = jwt::PublicKey::Rsa(rsa::RsaPublicKey::from(crate::keys::rsa_b()));
    let error = parse_text(&token, |_| Ok(other.clone())).unwrap_err();
    assert_eq!(flags(&error), jwt::VALIDATION_ERROR_SIGNATURE_INVALID);
}

#[test]
fn a_panicking_key_function_unwinds_without_poisoning_the_registry() {
    let token = signed("{}");
    let outcome = s3lite_testkit::catch_panic(|| parse_text(&token, |_| -> anyhow::Result<Vec<u8>> { panic!("kms down") }));
    assert_eq!(outcome.unwrap_err(), "kms down");
    assert!(parse(&token).is_ok());
    assert!(jwt::get_signing_method("HS256").is_some());
}

#[test]
fn a_panicking_signing_method_factory_does_not_lock_up_the_registry() {
    jwt::register_signing_method(
        "X-PANICS",
        Box::new(|| -> Arc<dyn SigningMethod> { panic!("factory exploded") }),
    );
    let outcome = s3lite_testkit::catch_panic(|| jwt::get_signing_method("X-PANICS").map(|signer| signer.alg()));
    assert_eq!(outcome.unwrap_err(), "factory exploded");
    assert!(
        jwt::get_signing_method("HS512").is_some(),
        "the read lock was released by the unwind"
    );
    let hs = || -> Arc<dyn SigningMethod> {
        Arc::new(jwt::SigningMethodHMAC {
            name: "HS256".into(),
            hash: jwt::crypto::SHA256,
        })
    };
    jwt::register_signing_method("X-PANICS", Box::new(hs));
    assert_eq!(jwt::get_signing_method("X-PANICS").unwrap().alg(), "HS256");
}

#[test]
fn valid_methods_restrict_the_accepted_algorithms() {
    let only_hs512 = Parser { valid_methods: vec!["HS512".into()] };
    let error = parse_with(&only_hs512, &signed("{}"), key_fn()).0.unwrap_err();
    assert_eq!(
        (flags(&error), error.to_string().as_str()),
        (jwt::VALIDATION_ERROR_SIGNATURE_INVALID, "signing method HS256 is invalid")
    );
    let either = Parser { valid_methods: vec!["HS512".into(), "HS256".into()] };
    assert!(parse_with(&either, &signed("{}"), key_fn()).0.unwrap().valid);
}
