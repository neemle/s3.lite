//! `jwt_v4`: `Token` and `Parser`.
use crate::common::{b64, hs_token, now, token_with_header};
use s3lite_auth::jwt_v4::{self as jwt, Claims, MapClaims, Parser, SigningMethod, Token};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;

const KEY: &[u8] = b"parser-test-key";

fn hs256() -> Arc<dyn SigningMethod> {
    jwt::GetSigningMethod("HS256").unwrap()
}

/// Claims whose validation outcome is chosen by the `mode` member.
#[derive(Default, Serialize, Deserialize)]
struct TestClaims {
    #[serde(default)]
    mode: String,
    #[serde(default)]
    sub: String,
}

impl Claims for TestClaims {
    fn Valid(&self) -> anyhow::Result<()> {
        match self.mode.as_str() {
            "validation" => Err(anyhow::Error::new(jwt::NewValidationError(
                "custom validation",
                jwt::ValidationErrorIssuer,
            ))),
            "plain" => Err(anyhow::anyhow!("plain failure")),
            _ => Ok(()),
        }
    }
    fn ToJSON(&self) -> anyhow::Result<Vec<u8>> {
        Ok(serde_json::to_vec(self)?)
    }
    fn FromJSON(&mut self, data: &[u8]) -> anyhow::Result<()> {
        *self = serde_json::from_slice(data)?;
        Ok(())
    }
}

type KeyFn = Box<dyn Fn(&Token) -> anyhow::Result<Vec<u8>>>;

fn key_fn() -> KeyFn {
    Box::new(|_| Ok(KEY.to_vec()))
}

fn parse_with(p: &Parser, tok: &str, kf: KeyFn) -> (anyhow::Result<Token>, TestClaims) {
    let mut c = TestClaims::default();
    let r = p.ParseWithClaims(tok, &mut c, kf);
    (r, c)
}

fn parse(tok: &str) -> anyhow::Result<Token> {
    parse_with(&Parser::default(), tok, key_fn()).0
}

fn flags(e: &anyhow::Error) -> u32 {
    e.downcast_ref::<jwt::ValidationError>()
        .expect("a ValidationError")
        .Errors
}

fn signed(payload: &str) -> String {
    hs_token("HS256", payload, KEY)
}

#[test]
fn tokens_signed_by_the_library_match_an_independent_builder() {
    let t = jwt::New(&*hs256());
    let got = t.SignedString(KEY.to_vec()).unwrap();
    assert_eq!(got, hs_token("HS256", "{}", KEY));
    assert_eq!(t.SigningString().unwrap(), got.rsplit_once('.').unwrap().0);
    assert_eq!(
        b64(br#"{"alg":"HS256","typ":"JWT"}"#),
        got.split('.').next().unwrap(),
        "header keys are sorted"
    );
}

#[test]
fn new_with_claims_embeds_the_claims_json() {
    let c = TestClaims {
        mode: "ok".into(),
        sub: "me".into(),
    };
    let t = jwt::NewWithClaims(&*hs256(), &c);
    assert_eq!(t.Claims, json!({"mode": "ok", "sub": "me"}));
    assert!(!t.Valid && t.Raw.is_empty() && t.Signature.is_empty());
    assert_eq!(t.Header["alg"], "HS256");
    assert_eq!(t.Header["typ"], "JWT");
    let tok = t.SignedString(KEY).unwrap();
    assert_eq!(tok, hs_token("HS256", r#"{"mode":"ok","sub":"me"}"#, KEY));
}

struct Broken(Vec<u8>);

impl Claims for Broken {
    fn Valid(&self) -> anyhow::Result<()> {
        Ok(())
    }
    fn ToJSON(&self) -> anyhow::Result<Vec<u8>> {
        if self.0.is_empty() {
            anyhow::bail!("cannot encode")
        }
        Ok(self.0.clone())
    }
    fn FromJSON(&mut self, _: &[u8]) -> anyhow::Result<()> {
        Ok(())
    }
}

#[test]
fn claims_that_cannot_be_encoded_become_an_empty_object() {
    let t = jwt::NewWithClaims(&*hs256(), &Broken(Vec::new()));
    assert_eq!(t.SignedString(KEY).unwrap(), hs_token("HS256", "{}", KEY));
}

#[test]
fn claims_that_encode_to_nothing_are_signed_as_null() {
    struct Nothing;
    impl Claims for Nothing {
        fn Valid(&self) -> anyhow::Result<()> {
            Ok(())
        }
        fn ToJSON(&self) -> anyhow::Result<Vec<u8>> {
            Ok(Vec::new())
        }
        fn FromJSON(&mut self, _: &[u8]) -> anyhow::Result<()> {
            Ok(())
        }
    }
    let t = jwt::NewWithClaims(&*hs256(), &Nothing);
    assert_eq!(t.Claims, Value::Null);
    assert_eq!(t.SignedString(KEY).unwrap(), hs_token("HS256", "null", KEY));
}

#[test]
fn signing_needs_a_method_and_a_matching_key() {
    let mut t = jwt::New(&*hs256());
    let wrong: Box<dyn std::any::Any + Send + Sync> = Box::new(5u8);
    assert_eq!(t.SignedString(wrong).unwrap_err().to_string(), "key is of invalid type");
    t.Method = None;
    assert_eq!(
        t.SignedString(KEY.to_vec()).unwrap_err().to_string(),
        "jwt: token has no signing method"
    );
}

#[test]
fn token_debug_shows_raw_and_valid() {
    let tok = signed(r#"{"sub":"x"}"#);
    let t = parse(&tok).unwrap();
    let dbg = format!("{t:?}");
    assert!(
        dbg.contains("Raw") && dbg.contains(&tok) && dbg.contains("Valid: true"),
        "{dbg}"
    );
}

#[test]
fn a_valid_token_is_parsed_verified_and_marked() {
    let tok = signed(&format!(r#"{{"sub":"me","exp":{}}}"#, now() + 60));
    let (r, claims) = parse_with(&Parser::default(), &tok, key_fn());
    let t = r.unwrap();
    assert!(t.Valid);
    assert_eq!((t.Raw.as_str(), claims.sub.as_str()), (tok.as_str(), "me"));
    assert_eq!(t.Header["alg"], "HS256");
    assert_eq!(t.Claims["sub"], "me");
    assert_eq!(t.Signature, tok.rsplit_once('.').unwrap().1);
    assert_eq!(t.Method.unwrap().Alg(), "HS256");
}

#[test]
fn parse_returns_map_claims() {
    let tok = signed(r#"{"a":1,"b":["x"]}"#);
    let (t, claims): (Token, MapClaims) = jwt::Parse(&tok, |_| Ok(KEY.to_vec())).unwrap();
    assert!(t.Valid);
    assert_eq!(Value::Object(claims), json!({"a": 1, "b": ["x"]}));
    assert!(jwt::Parse(&tok, |_| Ok(b"wrong".to_vec())).is_err());
    let mut c = MapClaims::new();
    assert!(jwt::ParseWithClaims(&tok, &mut c, |_| Ok(KEY.to_vec())).unwrap().Valid);
    assert_eq!(c["a"], 1);
    let (unverified, parts) = jwt::ParseUnverified(&tok, &mut c).unwrap();
    assert!(!unverified.Valid);
    assert_eq!(parts.len(), 3);
}

#[test]
fn signature_failures_carry_the_flag_and_the_inner_error() {
    let tok = signed("{}");
    let e = parse_with(&Parser::default(), &tok, Box::new(|_| Ok(b"other".to_vec())))
        .0
        .unwrap_err();
    assert_eq!(flags(&e), jwt::ValidationErrorSignatureInvalid);
    assert_eq!(e.to_string(), "signature is invalid");
    let empty_key = parse_with(&Parser::default(), &tok, Box::new(|_| Ok(Vec::new()))).0;
    assert_eq!(empty_key.unwrap_err().to_string(), "signature is invalid");
    let e = jwt::Parse(&tok, |_| Ok(5u8)).unwrap_err();
    assert_eq!(
        (flags(&e), e.to_string().as_str()),
        (jwt::ValidationErrorSignatureInvalid, "key is of invalid type")
    );
}

#[test]
fn claim_validation_errors_are_collected_with_signature_errors() {
    let tok = signed(r#"{"mode":"validation"}"#);
    let e = parse(&tok).unwrap_err();
    assert_eq!(
        (flags(&e), e.to_string().as_str()),
        (jwt::ValidationErrorIssuer, "custom validation")
    );
    let e = parse_with(&Parser::default(), &tok, Box::new(|_| Ok(b"bad".to_vec())))
        .0
        .unwrap_err();
    assert_eq!(
        flags(&e),
        jwt::ValidationErrorIssuer | jwt::ValidationErrorSignatureInvalid
    );
    assert_eq!(e.to_string(), "signature is invalid", "the inner error is shown first");
}

#[test]
fn a_plain_claims_error_is_flagged_as_claims_invalid() {
    let e = parse(&signed(r#"{"mode":"plain"}"#)).unwrap_err();
    assert_eq!(
        (flags(&e), e.to_string().as_str()),
        (jwt::ValidationErrorClaimsInvalid, "plain failure")
    );
}

#[test]
fn skipping_claims_validation_still_checks_the_signature() {
    let p = jwt::NewParser(vec![jwt::WithoutClaimsValidation()]);
    assert!(p.SkipClaimsValidation);
    let tok = signed(r#"{"mode":"plain"}"#);
    assert!(parse_with(&p, &tok, key_fn()).0.unwrap().Valid);
    assert!(parse_with(&p, &tok, Box::new(|_| Ok(b"bad".to_vec()))).0.is_err());
}

#[test]
fn valid_methods_restrict_the_accepted_algorithms() {
    let p = jwt::NewParser(vec![jwt::WithValidMethods(vec!["HS512".into(), "HS384".into()])]);
    assert_eq!(p.ValidMethods, ["HS512", "HS384"]);
    let e = parse_with(&p, &signed("{}"), key_fn()).0.unwrap_err();
    assert_eq!(
        (flags(&e), e.to_string().as_str()),
        (jwt::ValidationErrorSignatureInvalid, "signing method HS256 is invalid")
    );
    assert!(parse_with(&p, &hs_token("HS384", "{}", KEY), key_fn()).0.is_ok());
}

#[test]
fn parser_options_compose() {
    let p = jwt::NewParser(vec![
        jwt::WithJSONNumber(),
        jwt::WithoutClaimsValidation(),
        jwt::WithValidMethods(vec![]),
    ]);
    assert!(p.UseJSONNumber && p.SkipClaimsValidation && p.ValidMethods.is_empty());
    let d = Parser::default();
    assert!(!d.UseJSONNumber && !d.SkipClaimsValidation && d.ValidMethods.is_empty());
}

#[test]
fn key_function_errors_are_unverifiable_unless_already_validation_errors() {
    let tok = signed("{}");
    let e = parse_with(&Parser::default(), &tok, Box::new(|_| anyhow::bail!("no such key")))
        .0
        .unwrap_err();
    assert_eq!(
        (flags(&e), e.to_string().as_str()),
        (jwt::ValidationErrorUnverifiable, "no such key")
    );
    let own = || anyhow::Error::new(jwt::NewValidationError("mine", jwt::ValidationErrorAudience));
    let e = parse_with(&Parser::default(), &tok, Box::new(move |_| Err(own())))
        .0
        .unwrap_err();
    assert_eq!(
        (flags(&e), e.to_string().as_str()),
        (jwt::ValidationErrorAudience, "mine")
    );
}

#[test]
fn the_key_function_sees_the_unverified_token() {
    let tok = hs_token("HS256", r#"{"sub":"x"}"#, KEY);
    let seen = std::cell::RefCell::new(String::new());
    let kf = |t: &Token| -> anyhow::Result<Vec<u8>> {
        seen.borrow_mut().push_str(t.Header["alg"].as_str().unwrap());
        assert!(!t.Valid);
        Ok(KEY.to_vec())
    };
    let mut c = TestClaims::default();
    Parser::default().ParseWithClaims(&tok, &mut c, kf).unwrap();
    assert_eq!(seen.borrow().as_str(), "HS256");
}

#[test]
fn malformed_tokens_are_flagged() {
    let good = signed("{}");
    let sig = good.rsplit_once('.').unwrap().1;
    let h = b64(br#"{"alg":"HS256"}"#);
    let cases: Vec<String> = vec![
        String::new(),
        "a.b".into(),
        "a.b.c.d".into(),
        format!("!!!.{}.{sig}", b64(b"{}")),
        format!("{}.{}.{sig}", b64(b"junk"), b64(b"{}")),
        format!("{h}.!!!.{sig}"),
        format!("{h}.{}.{sig}", b64(b"junk")),
        format!("{h}.{}.{sig}", b64(b"[1]")),
    ];
    for tok in cases {
        let e = parse(&tok).unwrap_err();
        assert_eq!(flags(&e), jwt::ValidationErrorMalformed, "{tok}: {e}");
    }
    let e = parse("a.b").unwrap_err();
    assert_eq!(e.to_string(), "token contains an invalid number of segments");
}

#[test]
fn a_bearer_prefix_gets_a_specific_message() {
    let e = parse(&format!("Bearer {}", signed("{}"))).unwrap_err();
    assert_eq!(
        (flags(&e), e.to_string().as_str()),
        (
            jwt::ValidationErrorMalformed,
            "tokenstring should not contain 'bearer '"
        )
    );
    let e = parse("Bearer !!!.e30.sig").unwrap_err();
    assert_eq!(e.to_string(), "tokenstring should not contain 'bearer '");
    let e = parse("Xearer !!!.e30.sig").unwrap_err();
    assert_ne!(e.to_string(), "tokenstring should not contain 'bearer '");
}

#[test]
fn the_algorithm_header_must_name_a_registered_method() {
    for (header, text) in [
        (r#"{"typ":"JWT"}"#, "signing method (alg) is unspecified."),
        (r#"{"alg":5}"#, "signing method (alg) is unspecified."),
        (r#"{"alg":"nope"}"#, "signing method (alg) is unavailable."),
        (r#"{"alg":"none"}"#, "signing method (alg) is unavailable."),
    ] {
        let tok = token_with_header("HS256", header, "{}", KEY);
        let e = parse(&tok).unwrap_err();
        assert_eq!(
            (flags(&e), e.to_string().as_str()),
            (jwt::ValidationErrorUnverifiable, text),
            "{header}"
        );
    }
}

#[test]
fn unverified_parsing_returns_the_segments_without_checking_anything() {
    let tok = hs_token("HS512", r#"{"sub":"z"}"#, b"some other key");
    let mut c = TestClaims::default();
    let (t, parts) = Parser::default().ParseUnverified(&tok, &mut c).unwrap();
    assert_eq!(c.sub, "z");
    assert_eq!(parts.join("."), tok);
    assert!(!t.Valid && t.Signature.is_empty());
    assert_eq!(t.Method.unwrap().Alg(), "HS512");
    let mut m = MapClaims::new();
    assert!(Parser::default().ParseUnverified("x", &mut m).is_err());
    assert!(Parser::default()
        .ParseUnverified(&format!("{}.{}.", b64(br#"{"alg":"HS256"}"#), ""), &mut c)
        .is_err());
}

#[test]
fn registered_claims_parse_through_the_generic_entry_point() {
    let tok = hs_token(
        "HS256",
        &format!(r#"{{"iss":"me","aud":"you","exp":{}}}"#, now() + 60),
        KEY,
    );
    let mut c = jwt::RegisteredClaims::default();
    let t = jwt::ParseWithClaims(&tok, &mut c, |_| Ok(KEY.to_vec())).unwrap();
    assert!(t.Valid);
    assert_eq!(
        (c.Issuer.as_str(), c.Audience.0.as_slice()),
        ("me", &["you".to_string()][..])
    );
    let expired = hs_token("HS256", &format!(r#"{{"exp":{}}}"#, now() - 60), KEY);
    let e = jwt::ParseWithClaims(&expired, &mut c, |_| Ok(KEY.to_vec())).unwrap_err();
    assert_eq!(flags(&e), jwt::ValidationErrorExpired);
}

#[test]
fn asymmetric_tokens_round_trip_through_the_parser() {
    let rsa = crate::keys::rsa_a();
    let tok = jwt::New(&*jwt::GetSigningMethod("RS256").unwrap())
        .SignedString(rsa.clone())
        .unwrap();
    let public = jwt::PublicKey::Rsa(rsa::RsaPublicKey::from(rsa));
    let (t, _) = jwt::Parse(&tok, |_| Ok(public.clone())).unwrap();
    assert!(t.Valid);
    let other = jwt::PublicKey::Rsa(rsa::RsaPublicKey::from(crate::keys::rsa_b()));
    let e = jwt::Parse(&tok, |_| Ok(other.clone())).unwrap_err();
    assert_eq!(flags(&e), jwt::ValidationErrorSignatureInvalid);
}

#[test]
fn a_panicking_key_function_unwinds_without_poisoning_the_registry() {
    let tok = signed("{}");
    let r = s3lite_testkit::catch_panic(|| jwt::Parse(&tok, |_| -> anyhow::Result<Vec<u8>> { panic!("kms down") }));
    assert_eq!(r.unwrap_err(), "kms down");
    assert!(parse(&tok).is_ok());
    assert!(jwt::GetSigningMethod("HS256").is_some());
}

#[test]
fn a_panicking_signing_method_factory_does_not_lock_up_the_registry() {
    jwt::RegisterSigningMethod(
        "X-PANICS",
        Box::new(|| -> Arc<dyn SigningMethod> { panic!("factory exploded") }),
    );
    let r = s3lite_testkit::catch_panic(|| jwt::GetSigningMethod("X-PANICS").map(|m| m.Alg()));
    assert_eq!(r.unwrap_err(), "factory exploded");
    assert!(
        jwt::GetSigningMethod("HS512").is_some(),
        "the read lock was released by the unwind"
    );
    let hs = || -> Arc<dyn SigningMethod> {
        Arc::new(jwt::SigningMethodHMAC {
            Name: "HS256".into(),
            Hash: jwt::crypto::SHA256,
        })
    };
    jwt::RegisterSigningMethod("X-PANICS", Box::new(hs));
    assert_eq!(jwt::GetSigningMethod("X-PANICS").unwrap().Alg(), "HS256");
}
