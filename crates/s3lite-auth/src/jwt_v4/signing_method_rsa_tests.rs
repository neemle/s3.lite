use super::*;
use crate::jwt_v4::signing_method::new_with_claims_json;
use crate::jwt_v4::parser::shared_tests::{every_path_of_the_parser, signed_with_kid, Tokens};
use crate::jwt_v4::signing_method::v_err;
use crate::jwt_v4::VALIDATION_ERROR_UNVERIFIABLE;
use rsa::BigUint;
use rsa::traits::PublicKeyParts;

const PRIME_P: &str = "F5C82EB4C33EBC7D94C229A557F035D9B686EA2E19062404BC58952E242873A9539D732F620C85E223CE8DB84CEBC229A2643A7371C93D9CF899494E6A3DCA17";
const PRIME_Q: &str = "FFF8B9CE6828F596B3BD4E98DC1DCA0AEEAF949BD02B864E28776393354D8E23766216CC95F33B3206541B927B5A37BF81FED0CD7AC9EB11A124A5CC54E52C5F";
const SMALL_PRIME_P: &str = "D1F21F302D0D343D62C7BDF791EA827FF5887895331D5BC2F842A9C9FC8738F7";
const SMALL_PRIME_Q: &str = "CF811AC0A8F39CDDD45DA53F66141B50D47F4514994FB7EBCE756990D9BED013";

fn key() -> rsa::RsaPrivateKey {
    let p = BigUint::parse_bytes(PRIME_P.as_bytes(), 16).expect("a hex prime");
    let q = BigUint::parse_bytes(PRIME_Q.as_bytes(), 16).expect("a hex prime");
    rsa::RsaPrivateKey::from_primes(vec![p, q], BigUint::from(65537u32)).expect("two 512 bit primes make a 1024 bit key")
}

fn small_key() -> rsa::RsaPrivateKey {
    let p = BigUint::parse_bytes(SMALL_PRIME_P.as_bytes(), 16).expect("a hex prime");
    let q = BigUint::parse_bytes(SMALL_PRIME_Q.as_bytes(), 16).expect("a hex prime");
    rsa::RsaPrivateKey::from_primes(vec![p, q], BigUint::from(65537u32)).expect("two 256 bit primes make a 512 bit key")
}

// The same keystore shape as the hmac parser tests, only the key type differs: the header's "kid"
// says which public key is presented, whether the keystore is down, or whether it holds nothing.
fn rsa_key_of_the_token(token: &crate::jwt_v4::Token) -> crate::prelude::Result<rsa::RsaPublicKey> {
    match token.header.get("kid").and_then(serde_json::Value::as_str) {
        Some("mine") => Ok(rsa::RsaPublicKey::from(key())),
        Some("other") => {
            let public = rsa::RsaPublicKey::from(key());
            rsa::RsaPublicKey::new(public.n().clone() + BigUint::from(2u8), public.e().clone())
                .map_err(|error| anyhow::anyhow!("{error}"))
        }
        Some("gone") => Err(anyhow::anyhow!("the keystore is down")),
        _ => Err(v_err("no key is registered for this token", VALIDATION_ERROR_UNVERIFIABLE)),
    }
}

fn method(alg: &str, hash: crypto::Hash) -> SigningMethodRSA {
    SigningMethodRSA { name: alg.to_string(), hash }
}

#[test]
fn an_rsa_signature_round_trips_for_every_hash() {
    let key = key();
    let public = rsa::RsaPublicKey::from(&key);
    for (alg, hash) in [("RS256", crypto::SHA256), ("RS384", crypto::SHA384), ("RS512", crypto::SHA512)] {
        let method = method(alg, hash);
        assert_eq!(method.alg(), alg);
        let signature = method.sign("a.b", &key).expect("the private key signs");
        assert_eq!(decode_segment(&signature).expect("the signature is base64url").len(), 128, "a 1024 bit key signs to 128 bytes");
        method.verify("a.b", &signature, &public).expect("the public key verifies");
    }
}

#[test]
fn the_verification_key_may_arrive_in_any_of_its_three_spellings() {
    let key = key();
    let method = method("RS256", crypto::SHA256);
    let signature = method.sign("a.b", &key).expect("the private key signs");
    method.verify("a.b", &signature, &rsa::RsaPublicKey::from(&key)).expect("a public key verifies");
    method.verify("a.b", &signature, &PublicKey::Rsa(rsa::RsaPublicKey::from(&key))).expect("the public key container is unwrapped");
    method.verify("a.b", &signature, &key).expect("the private key verifies its own signature");
}

#[test]
fn a_signature_that_was_not_made_for_this_message_is_refused() {
    let key = key();
    let public = rsa::RsaPublicKey::from(&key);
    let method = method("RS256", crypto::SHA256);
    let signature = method.sign("a.b", &key).expect("the private key signs");

    let error = method.verify("a.c", &signature, &public).err().expect("another message");
    assert_eq!(error.to_string(), "crypto/rsa: verification error");
    let error = method.verify("a.b", &encode_segment(&vec![9u8; 128]), &public).err().expect("a made up signature");
    assert_eq!(error.to_string(), "crypto/rsa: verification error");
    let error = method.verify("a.b", &encode_segment(&vec![9u8; 32]), &public).err().expect("a signature of the wrong size");
    assert_eq!(error.to_string(), "crypto/rsa: verification error");
    let error = method.verify("a.b", "!!!", &public).err().expect("not base64url");
    assert!(error.downcast_ref::<base64::DecodeError>().is_some(), "the decoder says why: {error}");
    let error = method.verify("a.b", &signature, &b"secret".to_vec()).err().expect("an hmac key is no rsa key");
    assert_eq!(error.to_string(), "key is of invalid type");
}

#[test]
fn signing_needs_the_private_key() {
    let key = key();
    let method = method("RS256", crypto::SHA256);
    let error = method.sign("a.b", &rsa::RsaPublicKey::from(&key)).err().expect("a public key cannot sign");
    assert_eq!(error.to_string(), "key is invalid");
    let error = method.sign("a.b", &b"secret".to_vec()).err().expect("an hmac key is no rsa key");
    assert_eq!(error.to_string(), "key is invalid");
}

#[test]
fn an_rsa_key_can_be_handed_to_the_token_directly() {
    let key = key();
    let token = new_with_claims_json(&method("RS256", crypto::SHA256), br#"{"sub":"qwen"}"#.to_vec());
    let signed = token.signed_string(key.clone()).expect("an RsaPrivateKey is a key");
    assert!(signed.starts_with("eyJhbGciOiJSUzI1NiIsInR5cCI6IkpXVCJ9."), "the header names RS256");

    let error = token.signed_string(rsa::RsaPublicKey::from(&key)).err().expect("an RsaPublicKey is a key too, but it cannot sign");
    assert_eq!(error.to_string(), "key is invalid");

    let tokens = Tokens {
        mine: signed_with_kid("RS256", "mine", r#"{"sub":"qwen"}"#, key.clone()),
        other: signed_with_kid("RS256", "other", r#"{"sub":"qwen"}"#, key.clone()),
        gone: signed_with_kid("RS256", "gone", r#"{"sub":"qwen"}"#, key.clone()),
        none: signed_with_kid("RS256", "none", r#"{"sub":"qwen"}"#, key.clone()),
        expired: signed_with_kid("RS256", "mine", r#"{"exp":1}"#, key.clone()),
    };
    every_path_of_the_parser(rsa_key_of_the_token as fn(&crate::jwt_v4::Token) -> crate::prelude::Result<rsa::RsaPublicKey>, &tokens);
}

#[test]
fn the_rsa_method_names_the_algorithm_it_was_built_for() {
    assert_eq!(method("RS256", crypto::SHA256).alg(), "RS256");
    assert_eq!(method("RS512", crypto::SHA512).alg(), "RS512");
}

#[test]
fn a_key_with_too_little_room_for_the_digest_refuses_to_sign() {
    let error = method("RS512", crypto::SHA512).sign("a.b", &small_key()).err().expect("a 512 bit key has no room for a sha-512 signature");
    assert_ne!(error.to_string(), "key is invalid", "the key is an rsa key; the rsa crate itself refuses it: {error}");
}

#[test]
fn a_cloned_rsa_method_is_the_same_method() {
    let key = key();
    let method = method("RS256", crypto::SHA256);
    let cloned = method.clone_arc();
    assert_eq!(cloned.alg(), "RS256");
    let signature = cloned.sign("a.b", &key).expect("the clone signs");
    method.verify("a.b", &signature, &rsa::RsaPublicKey::from(&key)).expect("the original verifies the clone's signature");
}
