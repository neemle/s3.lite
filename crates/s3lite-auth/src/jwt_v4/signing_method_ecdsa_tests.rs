use super::*;
use crate::jwt_v4::{EcdsaPrivateKey, EcdsaPublicKey, PublicKey};

fn p256_secret() -> p256::ecdsa::SigningKey {
    p256::ecdsa::SigningKey::from_bytes(&[7u8; 32].into()).expect("a fixed scalar is a P-256 key")
}

fn p384_secret() -> p384::ecdsa::SigningKey {
    p384::ecdsa::SigningKey::from_bytes(&[1u8; 48].into()).expect("a fixed scalar is a P-384 key")
}

fn p521_secret() -> p521::ecdsa::SigningKey {
    p521::ecdsa::SigningKey::from_bytes(&[1u8; 66].into()).expect("a fixed scalar is a P-521 key")
}

fn public(curve: &str) -> EcdsaPublicKey {
    match curve {
        "P-256" => {
            let point = p256_secret().verifying_key().to_sec1_bytes();
            EcdsaPublicKey::from_xy(curve, &point[1..33], &point[33..])
        }
        "P-384" => {
            let point = p384_secret().verifying_key().to_sec1_bytes();
            EcdsaPublicKey::from_xy(curve, &point[1..49], &point[49..])
        }
        _ => {
            let point = p521_secret().verifying_key().to_sec1_bytes();
            EcdsaPublicKey::from_xy(curve, &point[1..67], &point[67..])
        }
    }
}

fn method(alg: &str) -> SigningMethodECDSA {
    match alg {
        "ES256" => SigningMethodECDSA { name: alg.to_string(), hash: crypto::SHA256, key_size: 32, curve_bits: 256 },
        "ES384" => SigningMethodECDSA { name: alg.to_string(), hash: crypto::SHA384, key_size: 48, curve_bits: 384 },
        _ => SigningMethodECDSA { name: alg.to_string(), hash: crypto::SHA512, key_size: 66, curve_bits: 521 },
    }
}

fn secret(curve: &str) -> EcdsaPrivateKey {
    match curve {
        "P-256" => EcdsaPrivateKey::P256(p256_secret()),
        "P-384" => EcdsaPrivateKey::P384(p384_secret()),
        _ => EcdsaPrivateKey::P521(p521_secret()),
    }
}

#[test]
fn an_ecdsa_signature_round_trips_on_its_own_curve() {
    for (alg, curve) in [("ES256", "P-256"), ("ES384", "P-384"), ("ES512", "P-521")] {
        let method = method(alg);
        assert_eq!(method.alg(), alg);
        let signature = method.sign("a.b", &secret(curve)).expect("the private key signs");
        let raw = decode_segment(&signature).expect("the signature is base64url");
        assert_eq!(raw.len(), 2 * method.key_size, "{alg} signs to r and s of the curve size");
        method.verify("a.b", &signature, &public(curve)).expect("the public key verifies");
        method.verify("a.b", &signature, &PublicKey::Ecdsa(public(curve))).expect("the public key container is unwrapped");
    }
}

#[test]
fn a_key_of_another_curve_is_refused_by_the_algorithm() {
    let es256 = method("ES256");
    let error = es256.sign("a.b", &secret("P-384")).err().expect("a P-384 key makes a 96 byte signature, not a 64 byte one");
    assert_eq!(error.to_string(), "key is invalid");
    let error = es256.sign("a.b", &secret("P-521")).err().expect("a P-521 key wants a longer digest than SHA-256 gives");
    assert_eq!(error.to_string(), "ecdsa: the 32 byte digest is shorter than half the field size");
}

#[test]
fn a_signature_of_the_wrong_shape_or_for_another_message_is_one_verification_error() {
    let es256 = method("ES256");
    let signature = es256.sign("a.b", &secret("P-256")).expect("the private key signs");
    for (message, signature, key) in [
        ("a.b", encode_segment(&vec![7u8; 63]), public("P-256")),
        ("a.c", signature.clone(), public("P-256")),
        ("a.b", signature.clone(), EcdsaPublicKey::Invalid),
        ("a.b", encode_segment(&vec![7u8; 132]), public("P-256")),
    ] {
        let error = es256.verify(message, &signature, &key).err().expect("this does not verify");
        assert_eq!(error.to_string(), "crypto/ecdsa: verification error");
    }
    let error = es256.verify("a.b", "!!!", &public("P-256")).err().expect("not base64url");
    assert!(error.downcast_ref::<base64::DecodeError>().is_some(), "the decoder says why: {error}");
}

#[test]
fn a_key_that_is_not_an_ecdsa_key_is_refused() {
    let es256 = method("ES256");
    let error = es256.sign("a.b", &b"secret".to_vec()).err().expect("an hmac key is no ecdsa key");
    assert_eq!(error.to_string(), "key is of invalid type");
    let error = es256.verify("a.b", "AAA", &b"secret".to_vec()).err().expect("the same for verification");
    assert_eq!(error.to_string(), "key is of invalid type");
}

#[test]
fn a_cloned_ecdsa_method_verifies_what_the_original_signed() {
    let es256 = method("ES256");
    let cloned = es256.clone_arc();
    assert_eq!(cloned.alg(), "ES256");
    let signature = cloned.sign("a.b", &secret("P-256")).expect("the clone signs");
    es256.verify("a.b", &signature, &public("P-256")).expect("the original verifies the clone's signature");
}
