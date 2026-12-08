use super::*;
use crate::jwt_v4::crypto;

fn point(curve: &str) -> Vec<u8> {
    match curve {
        "P-256" => p256::ecdsa::SigningKey::from_bytes(&[7u8; 32].into())
            .expect("a fixed scalar is a P-256 key")
            .verifying_key()
            .to_sec1_bytes()
            .to_vec(),
        "P-384" => p384::ecdsa::SigningKey::from_bytes(&[1u8; 48].into())
            .expect("a fixed scalar is a P-384 key")
            .verifying_key()
            .to_sec1_bytes()
            .to_vec(),
        _ => p521::ecdsa::SigningKey::from_bytes(&[1u8; 66].into())
            .expect("a fixed scalar is a P-521 key")
            .verifying_key()
            .to_sec1_bytes()
            .to_vec(),
    }
}

fn key(curve: &str) -> EcdsaPublicKey {
    match curve {
        "P-256" => EcdsaPublicKey::from_xy(curve, &point(curve)[1..33], &point(curve)[33..]),
        "P-384" => EcdsaPublicKey::from_xy(curve, &point(curve)[1..49], &point(curve)[49..]),
        _ => EcdsaPublicKey::from_xy(curve, &point(curve)[1..67], &point(curve)[67..]),
    }
}

#[test]
fn a_public_key_is_built_from_the_affine_point_of_its_curve() {
    for (curve, shown) in [("P-256", "EcdsaPublicKey(P-256)"), ("P-384", "EcdsaPublicKey(P-384)"), ("P-521", "EcdsaPublicKey(P-521)")] {
        let built = key(curve);
        assert!(!matches!(built, EcdsaPublicKey::Invalid), "a real point on {curve} builds a key");
        assert_eq!(format!("{built:?}"), shown, "the debug names the curve and nothing secret");
    }
    assert_eq!(format!("{:?}", EcdsaPublicKey::Invalid), "EcdsaPublicKey(invalid)");
}

#[test]
fn a_point_that_is_not_on_a_supported_curve_is_an_invalid_key() {
    assert!(matches!(EcdsaPublicKey::from_xy("P-224", &[1u8; 28], &[2u8; 28]), EcdsaPublicKey::Invalid), "P-224 is not a curve the reference JWT library can verify");
    assert!(matches!(EcdsaPublicKey::from_xy("", &[1u8; 32], &[2u8; 32]), EcdsaPublicKey::Invalid), "an unknown curve name");
    assert!(matches!(EcdsaPublicKey::from_xy("P-256", &[9u8; 33], &[2u8; 32]), EcdsaPublicKey::Invalid), "an x that does not fit the field");
    assert!(matches!(EcdsaPublicKey::from_xy("P-256", &[9u8; 32], &[2u8; 33]), EcdsaPublicKey::Invalid), "a y that does not fit the field");
    assert!(matches!(EcdsaPublicKey::from_xy("P-256", &[9u8; 32], &[2u8; 32]), EcdsaPublicKey::Invalid), "a point that is simply not on the curve");
    assert!(matches!(EcdsaPublicKey::from_xy("P-256", &[], &[]), EcdsaPublicKey::Invalid), "the point at infinity is not a key");
}

#[test]
fn leading_zeros_in_the_coordinates_do_not_change_the_key() {
    let plain = EcdsaPublicKey::from_xy("P-256", &point("P-256")[1..33], &point("P-256")[33..]);
    let mut x = vec![0u8; 8];
    x.extend_from_slice(&point("P-256")[1..33]);
    let mut y = vec![0u8; 8];
    y.extend_from_slice(&point("P-256")[33..]);
    let padded = EcdsaPublicKey::from_xy("P-256", &x, &y);

    use p256::ecdsa::signature::hazmat::PrehashSigner;
    let signer = p256::ecdsa::SigningKey::from_bytes(&[7u8; 32].into()).expect("the key these coordinates belong to");
    let hashed = crypto::SHA256.sum(b"a.b");
    let signature: p256::ecdsa::Signature = signer.sign_prehash(&hashed).expect("a prehash signature");
    let raw = signature.to_bytes();
    let (r, s) = raw.split_at(32);
    assert!(plain.verify_prehash(&hashed, r, s), "the plain key verifies");
    assert!(padded.verify_prehash(&hashed, r, s), "and so does the key built from zero padded coordinates");
}

#[test]
fn verify_prehash_accepts_only_a_real_signature_over_the_same_hash() {
    use p256::ecdsa::signature::hazmat::PrehashSigner;
    let signer = p256::ecdsa::SigningKey::from_bytes(&[7u8; 32].into()).expect("a fixed scalar is a P-256 key");
    let hashed = crypto::SHA256.sum(b"a.b");
    let signature: p256::ecdsa::Signature = signer.sign_prehash(&hashed).expect("a prehash signature");
    let raw = signature.to_bytes();
    let (r, s) = raw.split_at(32);
    let public = key("P-256");

    assert!(public.verify_prehash(&hashed, r, s));
    assert!(!public.verify_prehash(&crypto::SHA256.sum(b"a.c"), r, s), "another message does not verify");
    assert!(!public.verify_prehash(&hashed, s, r), "swapping r and s does not verify");
    assert!(!public.verify_prehash(&hashed, &[9u8; 33], s), "an r that does not fit the field is refused");
    assert!(!public.verify_prehash(&hashed, r, &[9u8; 33]), "nor is an s that does not fit the field");
    assert!(!EcdsaPublicKey::Invalid.verify_prehash(&hashed, r, s), "an invalid key verifies nothing");

    let mut padded_r = vec![0u8; 6];
    padded_r.extend_from_slice(r);
    assert!(public.verify_prehash(&hashed, &padded_r, s), "leading zeros in r are stripped before the check");
    assert!(public.verify_prehash(&hashed, &[0u8; 32], &[0u8; 32]) == false, "r and s of zero are not a signature");
}
