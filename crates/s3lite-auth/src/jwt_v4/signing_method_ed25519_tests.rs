use super::*;
use crate::jwt_v4::PublicKey;

fn secret(seed: u8) -> ed25519_dalek::SigningKey {
    ed25519_dalek::SigningKey::from_bytes(&[seed; 32])
}

#[test]
fn an_eddsa_signature_round_trips() {
    let key = secret(1);
    let method = SigningMethodEd25519;
    assert_eq!(method.alg(), "EdDSA");
    let signature = method.sign("a.b", &key).expect("the signing key signs");
    assert_eq!(decode_segment(&signature).expect("the signature is base64url").len(), 64, "an ed25519 signature is 64 bytes");
    method.verify("a.b", &signature, &key.verifying_key()).expect("the verifying key verifies");
    method.verify("a.b", &signature, &PublicKey::Ed25519(key.verifying_key().to_bytes().to_vec())).expect("the public key container is unwrapped");
}

#[test]
fn anything_that_is_not_this_key_and_this_message_is_one_verification_error() {
    let key = secret(1);
    let other = secret(2);
    let method = SigningMethodEd25519;
    let signature = method.sign("a.b", &key).expect("the signing key signs");
    for (message, signature, key) in [
        ("a.c", signature.clone(), PublicKey::Ed25519(secret(1).verifying_key().to_bytes().to_vec())),
        ("a.b", signature.clone(), PublicKey::Ed25519(other.verifying_key().to_bytes().to_vec())),
        ("a.b", encode_segment(&vec![9u8; 64]), PublicKey::Ed25519(secret(1).verifying_key().to_bytes().to_vec())),
        ("a.b", encode_segment(&vec![9u8; 32]), PublicKey::Ed25519(secret(1).verifying_key().to_bytes().to_vec())),
        ("a.b", signature.clone(), PublicKey::Ed25519(vec![9u8; 10])),
    ] {
        let error = method.verify(message, &signature, &key).err().expect("this does not verify");
        assert_eq!(error.to_string(), "ed25519: verification error");
    }
    let error = method.verify("a.b", "!!!", &key.verifying_key()).err().expect("not base64url");
    assert!(error.downcast_ref::<base64::DecodeError>().is_some(), "the decoder says why: {error}");
}

#[test]
fn a_key_that_is_not_an_ed25519_key_is_refused() {
    let method = SigningMethodEd25519;
    let error = method.sign("a.b", &b"secret".to_vec()).err().expect("an hmac key is no ed25519 key");
    assert_eq!(error.to_string(), "key is of invalid type");
    let error = method.verify("a.b", "AAA", &42u32).err().expect("the same for verification");
    assert_eq!(error.to_string(), "key is of invalid type");
}

#[test]
fn a_cloned_eddsa_method_verifies_what_the_original_signed() {
    let key = secret(1);
    let method = SigningMethodEd25519;
    let cloned = method.clone_arc();
    assert_eq!(cloned.alg(), "EdDSA");
    let signature = cloned.sign("a.b", &key).expect("the clone signs");
    method.verify("a.b", &signature, &key.verifying_key()).expect("the original verifies the clone's signature");
}

// The little-endian encoding of y = 2. The curve equation then asks for x^2 = 3 / (4d + 1), which is
// not a square modulo 2^255 - 19, so no ed25519 point has this encoding at all.
const NOT_A_POINT: [u8; 32] = [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

#[test]
fn thirty_bytes_that_are_not_a_point_on_the_curve_are_the_same_one_error() {
    let method = SigningMethodEd25519;
    let error = method
        .verify("a.b", &encode_segment(&vec![9u8; 64]), &PublicKey::Ed25519(NOT_A_POINT.to_vec()))
        .err()
        .expect("thirty bytes that name no curve point are not an ed25519 public key");
    assert_eq!(error.to_string(), "ed25519: verification error", "a key that cannot be read is not reported any differently");
}
