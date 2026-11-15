//! `jwtgo::VerifyKey` for decoded JWKS keys (the impl that used to sit in the root facade `vendor/jwtgo.rs`),
//! exercised with the RS256/384/512 tokens signed by Go (`fixtures/go_jwt/tokens.json`).
use s3lite_gostd::vendor::jwtgo::VerifyKey;
use s3lite_idp::internal::config::identity::openid::{crypto_PublicKey, JWKS};
use serde_json::Value;

fn entries() -> Vec<Value> {
    let raw = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_jwt/tokens.json")).unwrap();
    serde_json::from_str(&raw).unwrap()
}

fn key_of(e: &Value) -> crypto_PublicKey {
    let set: JWKS = serde_json::from_value(e["jwks"].clone()).unwrap();
    set.Keys[0].DecodePublicKey().unwrap()
}

fn case<'a>(e: &'a Value, name: &str) -> &'a str {
    e["cases"].as_array().unwrap().iter().find(|c| c["name"] == name).unwrap()["token"].as_str().unwrap()
}

fn entry<'a>(all: &'a [Value], alg: &str) -> &'a Value {
    all.iter().find(|e| e["alg"] == alg).unwrap()
}

fn split(tok: &str) -> (&str, &str) {
    tok.rsplit_once('.').unwrap()
}

#[test]
fn rsa_tokens_signed_by_go_verify_with_the_matching_hash() {
    let all = entries();
    for alg in ["RS256", "RS384", "RS512"] {
        let e = entry(&all, alg);
        let (signing, sig) = split(case(e, "good"));
        key_of(e).verifySignature(alg, signing, sig).unwrap_or_else(|er| panic!("{alg}: {er}"));
    }
}

#[test]
fn a_signature_made_with_another_hash_or_content_is_invalid() {
    let all = entries();
    let e = entry(&all, "RS256");
    let key = key_of(e);
    let (signing, sig) = split(case(e, "good"));
    // another hash of the same algorithm family
    assert_eq!(key.verifySignature("RS384", signing, sig).unwrap_err().to_string(), "signature is invalid");
    // changed content
    let (tsigning, tsig) = split(case(e, "tampered_payload"));
    assert_eq!(key.verifySignature("RS256", tsigning, tsig).unwrap_err().to_string(), "signature is invalid");
    // damaged signatures
    for name in ["flipped_signature", "truncated_signature"] {
        let (s, g) = split(case(e, name));
        assert!(key.verifySignature("RS256", s, g).is_err(), "{name}");
    }
    // not base64url
    assert!(key.verifySignature("RS256", signing, "***").is_err());
}

#[test]
fn the_algorithm_must_match_the_key_type() {
    let all = entries();
    let rsa = key_of(entry(&all, "RS256"));
    let (signing, sig) = split(case(entry(&all, "RS256"), "good"));
    for alg in ["ES256", "HS256", "RS3256", "RS25", "none"] {
        assert_eq!(rsa.verifySignature(alg, signing, sig).unwrap_err().to_string(), "key is of invalid type", "{alg}");
    }
    assert_eq!(rsa.verifySignature("RS999", signing, sig).unwrap_err().to_string(), "signing method RS999 is unavailable");
    assert_eq!(rsa.verifySignature("PS999", signing, sig).unwrap_err().to_string(), "signing method PS999 is unavailable");
    // PSS is a different scheme: the PKCS#1 v1.5 signature does not verify as PS256
    assert_eq!(rsa.verifySignature("PS256", signing, sig).unwrap_err().to_string(), "signature is invalid");
}

#[test]
fn an_unusable_rsa_key_is_reported_as_an_invalid_key() {
    let key = crypto_PublicKey::Rsa { N: 0u32.into(), E: 0 };
    assert_eq!(key.verifySignature("RS256", "a.b", "AAAA").unwrap_err().to_string(), "key is invalid");
}

#[test]
fn ecdsa_and_eddsa_keys_are_not_verified_by_the_legacy_entry_point() {
    let all = entries();
    let ec = key_of(entry(&all, "ES256"));
    let (signing, sig) = split(case(entry(&all, "ES256"), "good"));
    let e = ec.verifySignature("ES256", signing, sig).unwrap_err().to_string();
    assert!(e.contains("ECDSA signature verification is not implemented"), "{e}");
    let ed = key_of(entry(&all, "EdDSA"));
    let (signing, sig) = split(case(entry(&all, "EdDSA"), "good"));
    let e = ed.verifySignature("EdDSA", signing, sig).unwrap_err().to_string();
    assert!(e.contains("EdDSA signature verification is not implemented"), "{e}");
}
