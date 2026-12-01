use super::*;
use crate::jwt_v4::parser::shared_tests::{byte_key_of_the_token, every_path_of_the_parser, hmac_tokens, validation};
use crate::jwt_v4::signing_method::new_with_claims_json;
use crate::jwt_v4::{MapClaims, encode_segment, get_signing_method};
use crate::jwt_v4::{VALIDATION_ERROR_EXPIRED, VALIDATION_ERROR_MALFORMED, VALIDATION_ERROR_SIGNATURE_INVALID, VALIDATION_ERROR_UNVERIFIABLE};

// One key function for the whole crate: the header's "kid" decides what it answers, so the parser
// is never instantiated a second time just to show a different answer of the keystore.
const KEY: fn(&Token) -> Result<Vec<u8>> = byte_key_of_the_token;

fn signed(claims_json: &str, alg: &str, secret: &str) -> String {
    let method = get_signing_method(alg).expect("registered by default");
    let mut token = new_with_claims_json(method.as_ref(), claims_json.as_bytes().to_vec());
    token.header.insert("kid".to_string(), Value::String("mine".to_string()));
    token.signed_string(secret).expect("an hmac key signs")
}

#[test]
fn a_token_signed_with_the_key_is_parsed_and_marked_valid() {
    let token_string = signed(r#"{"sub":"qwen","exp":9999999999}"#, "HS256", "secret");
    let parser = Parser::default();
    let mut claims = MapClaims::new();
    let token = parser.parse_with_claims(&token_string, &mut claims, KEY).expect("the token verifies");
    assert!(token.valid);
    assert_eq!(token.raw, token_string);
    assert_eq!(token.signature, token_string.split('.').nth(2).expect("three segments"));
    assert_eq!(token.header["alg"], Value::String("HS256".to_string()));
    assert_eq!(token.claims_json, br#"{"sub":"qwen","exp":9999999999}"#);
    assert_eq!(claims["sub"], Value::String("qwen".to_string()));
}

#[test]
fn every_answer_of_the_keystore_travels_the_same_path_of_the_parser() {
    every_path_of_the_parser(KEY, &hmac_tokens());
}

#[test]
fn an_expired_token_is_refused_for_being_expired() {
    let token_string = signed(r#"{"exp":1}"#, "HS256", "secret");
    let parser = Parser::default();
    let mut claims = MapClaims::new();
    let error = parser.parse_with_claims(&token_string, &mut claims, KEY).err().expect("the token expired long ago");
    let reported = validation(&error);
    assert!(reported.is(VALIDATION_ERROR_EXPIRED));
    assert!(!reported.is(VALIDATION_ERROR_SIGNATURE_INVALID), "its signature was fine");
    assert_eq!(reported.text, "Token is expired");
}

#[test]
fn something_that_is_not_three_segments_is_not_a_token() {
    let parser = Parser::default();
    for bad in ["", "a", "a.b", "a.b.c.d"] {
        let mut claims = MapClaims::new();
        let error = parser.parse_with_claims(bad, &mut claims, KEY).err().expect("not a token");
        assert!(validation(&error).is(VALIDATION_ERROR_MALFORMED));
        assert_eq!(error.to_string(), "token contains an invalid number of segments");
    }
}

#[test]
fn a_header_that_is_not_base64url_is_malformed_and_a_bearer_prefix_says_so() {
    let parser = Parser::default();
    let body = format!("{}.{}.", "!!!", encode_segment(b"{}"));

    let mut claims = MapClaims::new();
    let error = parser.parse_with_claims(&body, &mut claims, KEY).err().expect("a broken header segment");
    assert!(validation(&error).is(VALIDATION_ERROR_MALFORMED));

    let mut claims = MapClaims::new();
    let error = parser
        .parse_with_claims(&format!("Bearer {body}"), &mut claims, KEY)
        .err()
        .expect("a bearer prefix is not part of the token");
    assert_eq!(error.to_string(), "tokenstring should not contain 'bearer '");
    assert!(validation(&error).is(VALIDATION_ERROR_MALFORMED));
}

#[test]
fn a_header_that_is_not_json_is_malformed() {
    let parser = Parser::default();
    let body = format!("{}.{}.", encode_segment(b"not json"), encode_segment(b"{}"));
    let mut claims = MapClaims::new();
    let error = parser.parse_with_claims(&body, &mut claims, KEY).err().expect("the header is not json");
    assert!(validation(&error).is(VALIDATION_ERROR_MALFORMED));
}

#[test]
fn a_payload_that_is_not_base64url_is_malformed() {
    let parser = Parser::default();
    let body = format!("{}.{}.", encode_segment(br#"{"alg":"HS256","typ":"JWT"}"#), "!!!");
    let mut claims = MapClaims::new();
    let error = parser.parse_with_claims(&body, &mut claims, KEY).err().expect("the payload is not base64url");
    assert!(validation(&error).is(VALIDATION_ERROR_MALFORMED));
}

#[test]
fn a_payload_that_is_not_json_is_malformed() {
    let parser = Parser::default();
    let body = format!("{}.{}.", encode_segment(br#"{"alg":"HS256","typ":"JWT"}"#), encode_segment(b"not json"));
    let mut claims = MapClaims::new();
    let error = parser.parse_with_claims(&body, &mut claims, KEY).err().expect("the payload is not json");
    assert!(validation(&error).is(VALIDATION_ERROR_MALFORMED));
}

#[test]
fn an_algorithm_that_is_not_registered_makes_the_token_unverifiable() {
    let parser = Parser::default();
    for header in [&br#"{"alg":"XX1","typ":"JWT"}"#[..], &br#"{"typ":"JWT"}"#[..], &br#"{"alg":256}"#[..]] {
        let body = format!("{}.{}.", encode_segment(header), encode_segment(b"{}"));
        let mut claims = MapClaims::new();
        let error = parser.parse_with_claims(&body, &mut claims, KEY).err().expect("no usable alg");
        let reported = validation(&error);
        assert!(reported.is(VALIDATION_ERROR_UNVERIFIABLE));
    }
    let body = format!("{}.{}.", encode_segment(br#"{"alg":"XX1","typ":"JWT"}"#), encode_segment(b"{}"));
    let mut claims = MapClaims::new();
    let error = parser.parse_with_claims(&body, &mut claims, KEY).err().expect("an unknown alg");
    assert_eq!(error.to_string(), "signing method (alg) is unavailable.");
}

#[test]
fn only_the_methods_the_parser_lists_are_accepted() {
    let token_string = signed(r#"{}"#, "HS256", "secret");
    let mut claims = MapClaims::new();
    let strict = Parser { valid_methods: vec!["HS384".to_string(), "RS256".to_string()] };
    let error = strict
        .parse_with_claims(&token_string, &mut claims, KEY)
        .err()
        .expect("HS256 is not on the list");
    assert!(validation(&error).is(VALIDATION_ERROR_SIGNATURE_INVALID));
    assert_eq!(error.to_string(), "signing method HS256 is invalid");

    let allowed = Parser { valid_methods: vec!["HS256".to_string()] };
    let mut claims = MapClaims::new();
    assert!(allowed.parse_with_claims(&token_string, &mut claims, KEY).expect("HS256 is on the list").valid);
}

#[test]
fn parse_unverified_splits_the_token_and_keeps_its_parts() {
    let token_string = signed(r#"{"sub":"qwen"}"#, "HS256", "secret");
    let parser = Parser::default();
    let mut claims = MapClaims::new();
    let (token, parts) = parser.parse_unverified(&token_string, &mut claims).expect("a real token");
    assert_eq!(parts, token_string.split('.').map(str::to_string).collect::<Vec<String>>());
    assert_eq!(token.raw, token_string);
    assert_eq!(token.signature, "", "nothing has been verified yet");
    assert!(!token.valid);
    assert_eq!(token.claims_json, br#"{"sub":"qwen"}"#);
    assert_eq!(token.method.alg(), "HS256");
}

// A claims type that accepts any bytes: the only way the JSON copy of the payload falls back to null.
struct LooseClaims {
    seen: Vec<u8>,
}

impl Claims for LooseClaims {
    fn valid(&self) -> Result<()> {
        Ok(())
    }
    fn to_json(&self) -> Result<Vec<u8>> {
        Ok(self.seen.clone())
    }
    fn from_json(&mut self, data: &[u8]) -> Result<()> {
        if data.is_empty() {
            return Err(anyhow::anyhow!("the payload is empty"));
        }
        self.seen = data.to_vec();
        Ok(())
    }
}

#[test]
fn a_payload_the_claims_type_accepts_but_json_does_not_becomes_a_null_copy() {
    let parser = Parser::default();
    let body = format!("{}.{}.", encode_segment(br#"{"alg":"HS256","typ":"JWT"}"#), encode_segment(b"00"));
    let mut claims = LooseClaims { seen: Vec::new() };
    let (token, parts) = parser.parse_unverified(&body, &mut claims).expect("the claims type decides what a payload is");
    assert_eq!(claims.seen, b"00");
    assert_eq!(parts.len(), 3);
    assert_eq!(token.claims, Value::Null, "the json copy falls back to null when json itself refuses the payload");
}

#[test]
fn a_second_claims_type_sees_the_same_refusals_of_the_parser() {
    let parser = Parser::default();
    let broken_header = format!("{}.{}.", "!!!", encode_segment(b"{}"));
    let bad_payload = format!("{}.{}.", encode_segment(b"not json"), encode_segment(b"{}"));
    let header_without_alg = format!("{}.{}.", encode_segment(br#"{"typ":"JWT"}"#), encode_segment(b"{}"));
    for bad in ["", "a.b", broken_header.as_str(), bad_payload.as_str(), header_without_alg.as_str()] {
        let mut claims = LooseClaims { seen: Vec::new() };
        let error = parser.parse_unverified(bad, &mut claims).err().expect("a broken token is refused whatever the claims type");
        assert!(validation(&error).is(VALIDATION_ERROR_MALFORMED) || validation(&error).is(VALIDATION_ERROR_UNVERIFIABLE));
    }

    let empty = format!("{}.{}.", encode_segment(br#"{"alg":"HS256","typ":"JWT"}"#), "");
    let mut claims = LooseClaims { seen: Vec::new() };
    let error = parser.parse_unverified(&empty, &mut claims).err().expect("these claims refuse an empty payload");
    assert_eq!(error.to_string(), "the payload is empty");
}