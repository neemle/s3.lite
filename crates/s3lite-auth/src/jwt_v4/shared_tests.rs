use crate::jwt_v4::signing_method::{new_with_claims_json, v_err};
use crate::jwt_v4::{IntoKey, MapClaims, Parser, Token, ValidationError, encode_segment, get_signing_method};
use crate::jwt_v4::{VALIDATION_ERROR_MALFORMED, VALIDATION_ERROR_SIGNATURE_INVALID, VALIDATION_ERROR_UNVERIFIABLE};
use crate::prelude::Result;
use std::any::Any;
use serde_json::Value;

// The five shapes of a well formed token that one key type has to answer.
pub(crate) struct Tokens {
    pub mine: String,
    pub other: String,
    pub gone: String,
    pub none: String,
    pub expired: String,
}

pub(crate) fn signed_with_kid<K: IntoKey>(alg: &str, kid: &str, claims_json: &str, key: K) -> String {
    let method = get_signing_method(alg).expect("registered by default");
    let mut token = new_with_claims_json(method.as_ref(), claims_json.as_bytes().to_vec());
    token.header.insert("kid".to_string(), Value::String(kid.to_string()));
    token.signed_string(key).expect("the key signs")
}

pub(crate) fn validation(error: &anyhow::Error) -> &ValidationError {
    error.downcast_ref::<ValidationError>().expect("the parser answers with a ValidationError")
}

/// every_path_of_the_parser - the same shapes of token through one key type, so every answer of
/// `parse_with_claims` is seen for that key type: no token, a broken segment, a key the keystore
/// refuses, a key that does not match, an expired claims set and a token that verifies.
pub(crate) fn every_path_of_the_parser<K: Any>(key_func: fn(&Token) -> Result<K>, tokens: &Tokens) {
    let parser = Parser::default();

    for bad in ["", "a", "a.b", "a.b.c.d"] {
        let mut claims = MapClaims::new();
        let error = parser
            .parse_with_claims(bad, &mut claims, key_func)
            .err()
            .expect("a token is exactly three segments");
        assert_eq!(error.to_string(), "token contains an invalid number of segments");
    }

    for broken in [
        format!("{}.{}.", "!!!", encode_segment(b"{}")),
        format!("{}.{}.", encode_segment(b"not json"), encode_segment(b"{}")),
        format!("{}.{}.", encode_segment(br#"{"alg":"HS256","typ":"JWT"}"#), "!!!"),
        format!("{}.{}.", encode_segment(br#"{"alg":"HS256","typ":"JWT"}"#), encode_segment(b"not json")),
        format!("{}.{}.", encode_segment(br#"{"alg":"XX1","typ":"JWT"}"#), encode_segment(b"{}")),
    ] {
        let mut claims = MapClaims::new();
        let error = parser
            .parse_with_claims(&broken, &mut claims, key_func)
            .err()
            .expect("a broken token never reaches the keystore");
        assert!(validation(&error).is(VALIDATION_ERROR_MALFORMED) || validation(&error).is(VALIDATION_ERROR_UNVERIFIABLE));
    }

    let strict = Parser { valid_methods: vec!["HS384".to_string()] };
    let mut claims = MapClaims::new();
    let error = strict
        .parse_with_claims(&tokens.mine, &mut claims, key_func)
        .err()
        .expect("the method of the token is not on the list");
    assert!(validation(&error).is(VALIDATION_ERROR_SIGNATURE_INVALID));

    let mut claims = MapClaims::new();
    let error = parser
        .parse_with_claims(&tokens.gone, &mut claims, key_func)
        .err()
        .expect("a keystore that is down cannot verify anything");
    assert!(validation(&error).is(VALIDATION_ERROR_UNVERIFIABLE));

    let mut claims = MapClaims::new();
    let error = parser
        .parse_with_claims(&tokens.none, &mut claims, key_func)
        .err()
        .expect("a key function that names its own validation error keeps it");
    assert_eq!(error.to_string(), "no key is registered for this token");

    let mut claims = MapClaims::new();
    let error = parser
        .parse_with_claims(&tokens.other, &mut claims, key_func)
        .err()
        .expect("another key does not verify");
    assert!(validation(&error).is(VALIDATION_ERROR_SIGNATURE_INVALID));

    let mut claims = MapClaims::new();
    let error = parser
        .parse_with_claims(&tokens.expired, &mut claims, key_func)
        .err()
        .expect("the claims expired long ago");
    assert_eq!(error.to_string(), "Token is expired");

    let mut claims = MapClaims::new();
    let token = parser
        .parse_with_claims(&tokens.mine, &mut claims, key_func)
        .expect("the matching key verifies the token");
    assert!(token.valid);
    assert_eq!(claims["sub"], Value::String("qwen".to_string()));
}

// The key function every parser test of this crate uses: the header's "kid" says which key the
// caller presents, exactly like a reference JWT library keyFunc, so one function answers with a
// key, with a different key, with its own validation error, and with a plain keystore failure.
pub(crate) fn byte_key_of_the_token(token: &Token) -> Result<Vec<u8>> {
    match token.header.get("kid").and_then(Value::as_str) {
        Some("mine") => Ok(b"secret".to_vec()),
        Some("other") => Ok(b"other".to_vec()),
        Some("gone") => Err(anyhow::anyhow!("the keystore is down")),
        _ => Err(v_err("no key is registered for this token", VALIDATION_ERROR_UNVERIFIABLE)),
    }
}

pub(crate) fn hmac_tokens() -> Tokens {
    Tokens {
        mine: signed_with_kid("HS256", "mine", r#"{"sub":"qwen"}"#, "secret"),
        other: signed_with_kid("HS256", "other", r#"{"sub":"qwen"}"#, "secret"),
        gone: signed_with_kid("HS256", "gone", r#"{"sub":"qwen"}"#, "secret"),
        none: signed_with_kid("HS256", "none", r#"{"sub":"qwen"}"#, "secret"),
        expired: signed_with_kid("HS256", "mine", r#"{"exp":1}"#, "secret"),
    }
}