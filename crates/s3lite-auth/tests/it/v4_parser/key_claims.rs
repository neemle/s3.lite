use s3lite_auth::jwt_v4 as jwt;
use crate::common::{b64, hs_token, now, parse_text, token_with_header};
use s3lite_auth::jwt_v4::{Claims, MapClaims, Parser, SigningMethod, Token};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;
use crate::v4_parser::constants::KEY;
use crate::v4_parser::test_claims::TestClaims;
use crate::v4_parser::key_fn::KeyFn;
use crate::v4_parser::broken::Broken;

fn hs256() -> Arc<dyn SigningMethod> {
    jwt::get_signing_method("HS256").unwrap()
}

pub(super) fn key_fn() -> KeyFn {
    Box::new(|_| Ok(KEY.to_vec()))
}

pub(super) fn parse_with(parser: &Parser, tok: &str, kf: KeyFn) -> (anyhow::Result<Token>, TestClaims) {
    let mut claims = TestClaims::default();
    let result = parser.parse_with_claims(tok, &mut claims, kf);
    (result, claims)
}

pub(super) fn parse(tok: &str) -> anyhow::Result<Token> {
    parse_with(&Parser::default(), tok, key_fn()).0
}

pub(super) fn flags(error: &anyhow::Error) -> u32 {
    error.downcast_ref::<jwt::ValidationError>()
        .expect("a ValidationError")
        .errors
}

pub(super) fn signed(payload: &str) -> String {
    hs_token("HS256", payload, KEY)
}

#[test]
fn tokens_signed_by_the_library_match_an_independent_builder() {
    let token = jwt::new(&*hs256());
    let got = token.signed_string(KEY.to_vec()).unwrap();
    assert_eq!(got, hs_token("HS256", "{}", KEY));
    assert_eq!(token.signing_string(), got.rsplit_once('.').unwrap().0);
    assert_eq!(
        b64(br#"{"alg":"HS256","typ":"JWT"}"#),
        got.split('.').next().unwrap(),
        "header keys are sorted"
    );
}

#[test]
fn new_with_claims_embeds_the_claims_json() {
    let claims = TestClaims {
        mode: "ok".into(),
        sub: "me".into(),
    };
    let unsigned = jwt::new_with_claims(&*hs256(), &claims);
    assert_eq!(unsigned.claims, json!({"mode": "ok", "sub": "me"}));
    assert!(!unsigned.valid && unsigned.raw.is_empty() && unsigned.signature.is_empty());
    assert_eq!(unsigned.header["alg"], "HS256");
    assert_eq!(unsigned.header["typ"], "JWT");
    let token = unsigned.signed_string(KEY).unwrap();
    assert_eq!(token, hs_token("HS256", r#"{"mode":"ok","sub":"me"}"#, KEY));
}

#[test]
fn claims_that_cannot_be_encoded_become_an_empty_object() {
    let token = jwt::new_with_claims(&*hs256(), &Broken(Vec::new()));
    assert_eq!(token.signed_string(KEY).unwrap(), hs_token("HS256", "{}", KEY));
}

#[test]
fn claims_that_encode_to_nothing_are_signed_as_null() {
    struct Nothing;
    impl Claims for Nothing {
        fn valid(&self) -> anyhow::Result<()> {
            Ok(())
        }
        fn to_json(&self) -> anyhow::Result<Vec<u8>> {
            Ok(Vec::new())
        }
        fn from_json(&mut self, _: &[u8]) -> anyhow::Result<()> {
            Ok(())
        }
    }
    let token = jwt::new_with_claims(&*hs256(), &Nothing);
    assert_eq!(token.claims, Value::Null);
    assert_eq!(token.signed_string(KEY).unwrap(), hs_token("HS256", "null", KEY));
}

#[test]
fn signing_needs_a_matching_key() {
    let token = jwt::new(&*hs256());
    let wrong: Box<dyn std::any::Any + Send + Sync> = Box::new(5u8);
    assert_eq!(token.signed_string(wrong).unwrap_err().to_string(), "key is of invalid type");
}

#[test]
fn token_debug_shows_raw_and_valid() {
    let token = signed(r#"{"sub":"x"}"#);
    let parsed = parse(&token).unwrap();
    let dbg = format!("{parsed:?}");
    assert!(
        dbg.contains("Raw") && dbg.contains(&token) && dbg.contains("Valid: true"),
        "{dbg}"
    );
}

#[test]
fn a_valid_token_is_parsed_verified_and_marked() {
    let token = signed(&format!(r#"{{"sub":"me","exp":{}}}"#, now() + 60));
    let (result, claims) = parse_with(&Parser::default(), &token, key_fn());
    let parsed = result.unwrap();
    assert!(parsed.valid);
    assert_eq!((parsed.raw.as_str(), claims.sub.as_str()), (token.as_str(), "me"));
    assert_eq!(parsed.header["alg"], "HS256");
    assert_eq!(parsed.claims["sub"], "me");
    assert_eq!(parsed.signature, token.rsplit_once('.').unwrap().1);
    assert_eq!(parsed.method.alg(), "HS256");
}

#[test]
fn parse_returns_map_claims() {
    let tok = signed(r#"{"a":1,"b":["x"]}"#);
    let (parsed, claims): (Token, MapClaims) = parse_text(&tok, |_| Ok(KEY.to_vec())).unwrap();
    assert!(parsed.valid);
    assert_eq!(Value::Object(claims), json!({"a": 1, "b": ["x"]}));
    assert!(parse_text(&tok, |_| Ok(b"wrong".to_vec())).is_err());
    let mut target = MapClaims::new();
    assert!(Parser::default().parse_with_claims(&tok, &mut target, |_| Ok(KEY.to_vec())).unwrap().valid);
    assert_eq!(target["a"], 1);
    let (unverified, parts) = Parser::default().parse_unverified(&tok, &mut target).unwrap();
    assert!(!unverified.valid);
    assert_eq!(parts.len(), 3);
}

#[test]
fn signature_failures_carry_the_flag_and_the_inner_error() {
    let token = signed("{}");
    let error = parse_with(&Parser::default(), &token, Box::new(|_| Ok(b"other".to_vec())))
        .0
        .unwrap_err();
    assert_eq!(flags(&error), jwt::VALIDATION_ERROR_SIGNATURE_INVALID);
    assert_eq!(error.to_string(), "signature is invalid");
    let empty_key = parse_with(&Parser::default(), &token, Box::new(|_| Ok(Vec::new()))).0;
    assert_eq!(empty_key.unwrap_err().to_string(), "signature is invalid");
    let error = parse_text(&token, |_| Ok(5u8)).unwrap_err();
    assert_eq!(
        (flags(&error), error.to_string().as_str()),
        (jwt::VALIDATION_ERROR_SIGNATURE_INVALID, "key is of invalid type")
    );
}

#[test]
fn claim_validation_errors_are_collected_with_signature_errors() {
    let token = signed(r#"{"mode":"validation"}"#);
    let error = parse(&token).unwrap_err();
    assert_eq!(
        (flags(&error), error.to_string().as_str()),
        (jwt::VALIDATION_ERROR_ISSUER, "custom validation")
    );
    let error = parse_with(&Parser::default(), &token, Box::new(|_| Ok(b"bad".to_vec())))
        .0
        .unwrap_err();
    assert_eq!(
        flags(&error),
        jwt::VALIDATION_ERROR_ISSUER | jwt::VALIDATION_ERROR_SIGNATURE_INVALID
    );
    assert_eq!(error.to_string(), "signature is invalid", "the inner error is shown first");
}

#[test]
fn a_plain_claims_error_is_flagged_as_claims_invalid() {
    let error = parse(&signed(r#"{"mode":"plain"}"#)).unwrap_err();
    assert_eq!(
        (flags(&error), error.to_string().as_str()),
        (jwt::VALIDATION_ERROR_CLAIMS_INVALID, "plain failure")
    );
}

#[test]
fn key_function_errors_are_unverifiable_unless_already_validation_errors() {
    let token = signed("{}");
    let error = parse_with(&Parser::default(), &token, Box::new(|_| anyhow::bail!("no such key")))
        .0
        .unwrap_err();
    assert_eq!(
        (flags(&error), error.to_string().as_str()),
        (jwt::VALIDATION_ERROR_UNVERIFIABLE, "no such key")
    );
    let own = || anyhow::Error::new(jwt::new_validation_error("mine", jwt::VALIDATION_ERROR_AUDIENCE));
    let error = parse_with(&Parser::default(), &token, Box::new(move |_| Err(own())))
        .0
        .unwrap_err();
    assert_eq!(
        (flags(&error), error.to_string().as_str()),
        (jwt::VALIDATION_ERROR_AUDIENCE, "mine")
    );
}

#[test]
fn the_key_function_sees_the_unverified_token() {
    let tok = hs_token("HS256", r#"{"sub":"x"}"#, KEY);
    let seen = std::cell::RefCell::new(String::new());
    let kf = |seen_token: &Token| -> anyhow::Result<Vec<u8>> {
        seen.borrow_mut().push_str(seen_token.header["alg"].as_str().unwrap());
        assert!(!seen_token.valid);
        Ok(KEY.to_vec())
    };
    let mut claims = TestClaims::default();
    Parser::default().parse_with_claims(&tok, &mut claims, kf).unwrap();
    assert_eq!(seen.borrow().as_str(), "HS256");
}

#[test]
fn malformed_tokens_are_flagged() {
    let good = signed("{}");
    let signal = good.rsplit_once('.').unwrap().1;
    let header = b64(br#"{"alg":"HS256"}"#);
    let cases: Vec<String> = vec![
        String::new(),
        "a.b".into(),
        "a.b.c.d".into(),
        format!("!!!.{}.{signal}", b64(b"{}")),
        format!("{}.{}.{signal}", b64(b"junk"), b64(b"{}")),
        format!("{header}.!!!.{signal}"),
        format!("{header}.{}.{signal}", b64(b"junk")),
        format!("{header}.{}.{signal}", b64(b"[1]")),
    ];
    for token in cases {
        let error = parse(&token).unwrap_err();
        assert_eq!(flags(&error), jwt::VALIDATION_ERROR_MALFORMED, "{token}: {error}");
    }
    let error = parse("a.b").unwrap_err();
    assert_eq!(error.to_string(), "token contains an invalid number of segments");
}

#[test]
fn a_bearer_prefix_gets_a_specific_message() {
    let error = parse(&format!("Bearer {}", signed("{}"))).unwrap_err();
    assert_eq!(
        (flags(&error), error.to_string().as_str()),
        (
            jwt::VALIDATION_ERROR_MALFORMED,
            "tokenstring should not contain 'bearer '"
        )
    );
    let error = parse("Bearer !!!.e30.sig").unwrap_err();
    assert_eq!(error.to_string(), "tokenstring should not contain 'bearer '");
    let error = parse("Xearer !!!.e30.sig").unwrap_err();
    assert_ne!(error.to_string(), "tokenstring should not contain 'bearer '");
}
