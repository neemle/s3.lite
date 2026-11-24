//! Deterministic test keys (never used outside the tests): two RSA-1024 keys from fixtures, fixed-scalar EC and
//! Ed25519 keys.
use rsa::pkcs8::DecodePrivateKey;
use crate::jwt_v4::{EcdsaPrivateKey, EcdsaPublicKey};
use std::sync::OnceLock;

pub fn rsa_a() -> &'static rsa::RsaPrivateKey {
    static K: OnceLock<rsa::RsaPrivateKey> = OnceLock::new();
    K.get_or_init(|| rsa::RsaPrivateKey::from_pkcs8_pem(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/rsa_a.p8"))).unwrap())
}

pub fn rsa_b() -> &'static rsa::RsaPrivateKey {
    static K: OnceLock<rsa::RsaPrivateKey> = OnceLock::new();
    K.get_or_init(|| rsa::RsaPrivateKey::from_pkcs8_pem(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/rsa_b.p8"))).unwrap())
}

pub fn rsa_tiny() -> &'static rsa::RsaPrivateKey {
    static K: OnceLock<rsa::RsaPrivateKey> = OnceLock::new();
    K.get_or_init(|| rsa::RsaPrivateKey::from_pkcs8_pem(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/rsa_tiny.p8"))).unwrap())
}

pub fn p256_sk() -> p256::ecdsa::SigningKey {
    p256::ecdsa::SigningKey::from_slice(&[7u8; 32]).unwrap()
}

pub fn p384_sk() -> p384::ecdsa::SigningKey {
    p384::ecdsa::SigningKey::from_slice(&[7u8; 48]).unwrap()
}

pub fn p521_sk() -> p521::ecdsa::SigningKey {
    let mut scalar = [7u8; 66];
    scalar[0] = 1; // the group order of P-521 is 521 bits: the top byte holds one bit
    p521::ecdsa::SigningKey::from_slice(&scalar).unwrap()
}

pub fn ed_sk() -> ed25519_dalek::SigningKey {
    ed25519_dalek::SigningKey::from_bytes(&[9u8; 32])
}

pub fn ec_private(curve: &str) -> EcdsaPrivateKey {
    match curve {
        "P-256" => EcdsaPrivateKey::P256(p256_sk()),
        "P-384" => EcdsaPrivateKey::P384(p384_sk()),
        _ => EcdsaPrivateKey::P521(p521_sk()),
    }
}

pub fn ec_public(curve: &str) -> EcdsaPublicKey {
    match curve {
        "P-256" => EcdsaPublicKey::P256(*p256_sk().verifying_key()),
        "P-384" => EcdsaPublicKey::P384(*p384_sk().verifying_key()),
        _ => EcdsaPublicKey::P521(p521::ecdsa::VerifyingKey::from(&p521_sk())),
    }
}

/// Affine coordinates (X, Y) of the public key of `curve`.
pub fn ec_xy(curve: &str) -> (Vec<u8>, Vec<u8>) {
    match curve {
        "P-256" => split(p256_sk().verifying_key().to_sec1_point(false).as_bytes()),
        "P-384" => split(p384_sk().verifying_key().to_sec1_point(false).as_bytes()),
        _ => split(
            p521::ecdsa::VerifyingKey::from(&p521_sk())
                .to_sec1_point(false)
                .as_bytes(),
        ),
    }
}

fn split(sec1: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let n = (sec1.len() - 1) / 2;
    (sec1[1..1 + n].to_vec(), sec1[1 + n..].to_vec())
}
