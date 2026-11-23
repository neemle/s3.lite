use s3lite_auth::jwt_v4 as jwt;
use crate::common::b64;
use crate::keys::{ec_private, ec_public, ec_xy, ed_sk, p256_sk, p384_sk, rsa_a, rsa_b};
use s3lite_auth::jwt_v4::{EcdsaPublicKey, PublicKey, SigningMethod, crypto};
use std::any::Any;
use std::sync::Arc;
use crate::v4_asymmetric::constants::SIGNING;
use crate::v4_asymmetric::rsa_ecdsa::method;

#[test]
fn ecdsa_public_keys_from_bad_coordinates_never_verify() {
    let (x, y) = ec_xy("P-256");
    let keys = [
        EcdsaPublicKey::from_xy("P-224", &x, &y),
        EcdsaPublicKey::from_xy("", &x, &y),
        EcdsaPublicKey::from_xy("P-256", &[1u8; 33], &y),
        EcdsaPublicKey::from_xy("P-256", &x, &[1u8; 33]),
        EcdsaPublicKey::from_xy("P-256", &x, &x),
        EcdsaPublicKey::from_xy("P-384", &x, &y),
        EcdsaPublicKey::from_xy("P-521", &x, &y),
    ];
    let signal = method("ES256").sign(SIGNING, &ec_private("P-256")).unwrap();
    for k in &keys {
        assert_eq!(format!("{k:?}"), "EcdsaPublicKey(invalid)");
        assert!(method("ES256").verify(SIGNING, &signal, k).is_err());
    }
}

#[test]
fn ecdsa_key_debug_names_the_curve() {
    assert_eq!(format!("{:?}", ec_public("P-256")), "EcdsaPublicKey(P-256)");
    assert_eq!(format!("{:?}", ec_public("P-384")), "EcdsaPublicKey(P-384)");
    assert_eq!(format!("{:?}", ec_public("P-521")), "EcdsaPublicKey(P-521)");
    assert!(format!("{:?}", PublicKey::Ecdsa(EcdsaPublicKey::Invalid)).contains("invalid"));
}

#[test]
fn eddsa_matches_the_reference_signature() {
    use ed25519_dalek::Signer;
    let signer = method("EdDSA");
    let ours = signer.sign(SIGNING, &ed_sk()).unwrap();
    assert_eq!(
        ours,
        jwt::encode_segment(&ed_sk().sign(SIGNING.as_bytes()).to_bytes()),
        "Ed25519 is deterministic"
    );
    signer.verify(SIGNING, &ours, &ed_sk().verifying_key()).unwrap();
    signer.verify(
        SIGNING,
        &ours,
        &PublicKey::Ed25519(ed_sk().verifying_key().to_bytes().to_vec()),
    )
    .unwrap();
}

#[test]
fn eddsa_rfc8037_vector() {
    // RFC 8037 appendix A.4: Ed25519 signing of the JWS "eyJhbGciOiJFZERTQSJ9.RXhhbXBsZSBvZiBFZDI1NTE5IHNpZ25pbmc".
    let seed = jwt::decode_segment("nWGxne_9WmC6hEr0kuwsxERJxWl7MmkZcDusAxyuf2A").unwrap();
    let x = jwt::decode_segment("11qYAYKxCrfVS_7TyWQHOg7hcvPapiMlrwIaaPcHURo").unwrap();
    let sk = ed25519_dalek::SigningKey::from_bytes(seed.as_slice().try_into().unwrap());
    assert_eq!(sk.verifying_key().to_bytes().to_vec(), x);
    let input = "eyJhbGciOiJFZERTQSJ9.RXhhbXBsZSBvZiBFZDI1NTE5IHNpZ25pbmc";
    let want = "hgyY0il_MGCjP0JzlnLWG1PPOt7-09PGcvMg3AIbQR6dWbhijcNR4ki4iylGjg5BhVsPt9g7sVvpAr_MuM0KAg";
    assert_eq!(method("EdDSA").sign(input, &sk).unwrap(), want);
}

#[test]
fn eddsa_rejects_bad_input() {
    let signer = method("EdDSA");
    let vk = ed_sk().verifying_key();
    let signal = signer.sign(SIGNING, &ed_sk()).unwrap();
    assert_eq!(
        signer.verify(SIGNING, &signal, &1u8).unwrap_err().to_string(),
        "key is of invalid type"
    );
    assert_eq!(signer.sign(SIGNING, &vk).unwrap_err().to_string(), "key is of invalid type");
    assert!(signer.verify(SIGNING, "!!!", &vk).is_err());
}

#[test]
fn eddsa_verification_failures_share_one_error() {
    let signer = method("EdDSA");
    let vk = ed_sk().verifying_key();
    let signal = signer.sign(SIGNING, &ed_sk()).unwrap();
    let verification = "ed25519: verification error";
    assert_eq!(
        signer.verify("other.input", &signal, &vk).unwrap_err().to_string(),
        verification
    );
    assert_eq!(
        signer.verify(SIGNING, &b64(&[0u8; 63]), &vk).unwrap_err().to_string(),
        verification
    );
    assert_eq!(
        signer.verify(SIGNING, &signal, &PublicKey::Ed25519(vec![1, 2, 3]))
            .unwrap_err()
            .to_string(),
        verification
    );
    let off_curve = (0..=255u8)
        .map(|byte| [byte; 32])
        .find(|k| ed25519_dalek::VerifyingKey::from_bytes(k).is_err())
        .unwrap();
    assert_eq!(
        signer.verify(SIGNING, &signal, &PublicKey::Ed25519(off_curve.to_vec()))
            .unwrap_err()
            .to_string(),
        verification
    );
    assert_eq!(signer.clone_arc().alg(), "EdDSA");
}

#[test]
fn public_key_container_is_cloneable_and_debuggable() {
    let keys = [
        PublicKey::Rsa(rsa::RsaPublicKey::from(rsa_a())),
        PublicKey::Ecdsa(ec_public("P-256")),
        PublicKey::Ed25519(vec![1, 2, 3]),
    ];
    for k in &keys {
        assert!(!format!("{:?}", k.clone()).is_empty());
    }
    let any: &dyn Any = &keys[2];
    assert!(any.is::<PublicKey>());
}
