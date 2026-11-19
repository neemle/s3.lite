//! `jwt_v4`: RSA (PKCS#1 v1.5), ECDSA (P-256/384/521) and EdDSA signing methods, checked against the RustCrypto
//! high level APIs as independent implementations.
use crate::common::b64;
use crate::keys::{ec_private, ec_public, ec_xy, ed_sk, p256_sk, p384_sk, rsa_a, rsa_b};
use s3lite_auth::jwt_v4::{self as jwt, crypto, EcdsaPublicKey, PublicKey, SigningMethod};
use std::any::Any;
use std::sync::Arc;

const SIGNING: &str = "eyJhbGciOiJ4In0.eyJzdWIiOiJ4In0";

fn method(alg: &str) -> Arc<dyn SigningMethod> {
    jwt::get_signing_method(alg).unwrap()
}

fn rsa_method(name: &str, hash: crypto::Hash) -> jwt::SigningMethodRSA {
    jwt::SigningMethodRSA {
        name: name.into(),
        hash: hash,
    }
}

#[test]
fn rsa_sign_and_verify_round_trip_for_every_hash() {
    let public = rsa::RsaPublicKey::from(rsa_a());
    let methods = ["RS256", "RS384", "RS512"].map(method).into_iter().chain([
        Arc::new(rsa_method("RS3256", crypto::SHA3_256)) as Arc<dyn SigningMethod>,
        Arc::new(rsa_method("RS3384", crypto::SHA3_384)),
        Arc::new(rsa_method("RS3512", crypto::SHA3_512)),
    ]);
    for test_method in methods {
        let signal = test_method.sign(SIGNING, rsa_a()).unwrap();
        test_method.verify(SIGNING, &signal, &public)
            .unwrap_or_else(|error| panic!("{}: {error}", test_method.alg()));
        assert!(test_method.verify("other.input", &signal, &public).is_err(), "{}", test_method.alg());
    }
}

#[test]
fn rsa_signatures_interoperate_with_the_rustcrypto_pkcs1v15_implementation() {
    use rsa::signature::{SignatureEncoding, Signer, Verifier};
    let public = rsa::RsaPublicKey::from(rsa_a());
    let ours = method("RS256").sign(SIGNING, rsa_a()).unwrap();
    let vk = rsa::pkcs1v15::VerifyingKey::<sha2_rsa09::Sha256>::new(public.clone());
    let signal = rsa::pkcs1v15::Signature::try_from(jwt::decode_segment(&ours).unwrap().as_slice()).unwrap();
    vk.verify(SIGNING.as_bytes(), &signal)
        .expect("our RS256 signature verifies with the reference");
    let reference = rsa::pkcs1v15::SigningKey::<sha2_rsa09::Sha256>::new(rsa_a().clone()).sign(SIGNING.as_bytes());
    assert_eq!(
        ours,
        jwt::encode_segment(&reference.to_bytes()),
        "PKCS#1 v1.5 signatures are deterministic"
    );
    method("RS256")
        .verify(SIGNING, &jwt::encode_segment(&reference.to_bytes()), &public)
        .unwrap();
}

#[test]
fn rsa_verify_accepts_public_wrapped_and_private_keys() {
    let signing_method = method("RS384");
    let signal = signing_method.sign(SIGNING, rsa_a()).unwrap();
    let public = rsa::RsaPublicKey::from(rsa_a());
    signing_method.verify(SIGNING, &signal, &public).unwrap();
    signing_method.verify(SIGNING, &signal, &PublicKey::Rsa(public)).unwrap();
    signing_method.verify(SIGNING, &signal, rsa_a()).unwrap();
}

#[test]
fn rsa_verify_rejects_wrong_keys_and_bad_signatures() {
    let signing_method = method("RS256");
    let signal = signing_method.sign(SIGNING, rsa_a()).unwrap();
    let other = rsa::RsaPublicKey::from(rsa_b());
    assert_eq!(
        signing_method.verify(SIGNING, &signal, &other).unwrap_err().to_string(),
        "crypto/rsa: verification error"
    );
    assert_eq!(
        signing_method.verify(SIGNING, &signal, &7u8).unwrap_err().to_string(),
        "key is of invalid type"
    );
    assert_eq!(
        signing_method.verify(SIGNING, &signal, &PublicKey::Ed25519(vec![0; 32]))
            .unwrap_err()
            .to_string(),
        "key is of invalid type"
    );
    assert!(signing_method.verify(SIGNING, "!!!", rsa_a()).is_err());
    assert!(signing_method.verify(SIGNING, &b64(b"too short"), rsa_a()).is_err());
}

#[test]
fn rsa_sign_needs_a_private_key_and_a_supported_hash() {
    let signing_method = method("RS512");
    let public = rsa::RsaPublicKey::from(rsa_a());
    assert_eq!(signing_method.sign(SIGNING, &public).unwrap_err().to_string(), "key is invalid");
    assert_eq!(signing_method.sign(SIGNING, &1u8).unwrap_err().to_string(), "key is invalid");
    for hash in [crypto::SHA1, crypto::Hash(77)] {
        let bad = rsa_method("RSX", hash);
        let unavailable = "the requested hash function is unavailable";
        assert_eq!(bad.sign(SIGNING, rsa_a()).unwrap_err().to_string(), unavailable);
        assert_eq!(
            bad.verify(SIGNING, &b64(b"x"), rsa_a()).unwrap_err().to_string(),
            unavailable
        );
    }
}

#[test]
fn rsa_signing_fails_when_the_key_is_too_small_for_the_digest() {
    // A 512 bit modulus cannot hold a SHA-512 DigestInfo: signing is an error, not a panic.
    let caught = s3lite_testkit::catch_panic(|| method("RS512").sign(SIGNING, crate::keys::rsa_tiny()));
    assert!(caught.expect("no panic").is_err());
    method("RS256")
        .sign(SIGNING, crate::keys::rsa_tiny())
        .expect("a SHA-256 DigestInfo fits into 512 bits");
}

#[test]
fn rsa_method_names_and_clones() {
    let signing_method_rsa = rsa_method("RS256", crypto::SHA256);
    assert_eq!(signing_method_rsa.alg(), "RS256");
    assert_eq!(SigningMethod::alg(&signing_method_rsa), "RS256");
    assert_eq!(signing_method_rsa.clone_arc().alg(), "RS256");
}

#[test]
fn ecdsa_round_trip_on_every_curve() {
    for (alg, curve) in [("ES256", "P-256"), ("ES384", "P-384"), ("ES512", "P-521")] {
        let signing_method = method(alg);
        let signal = signing_method.sign(SIGNING, &ec_private(curve)).unwrap();
        let len = match alg {
            "ES256" => 64,
            "ES384" => 96,
            _ => 132,
        };
        assert_eq!(
            jwt::decode_segment(&signal).unwrap().len(),
            len,
            "r || s, each padded to the curve size"
        );
        signing_method.verify(SIGNING, &signal, &ec_public(curve))
            .unwrap_or_else(|error| panic!("{alg}: {error}"));
        signing_method.verify(SIGNING, &signal, &PublicKey::Ecdsa(ec_public(curve))).unwrap();
        assert_eq!(
            signing_method.verify("x.y", &signal, &ec_public(curve)).unwrap_err().to_string(),
            "crypto/ecdsa: verification error"
        );
    }
}

#[test]
fn ecdsa_interoperates_with_the_rustcrypto_implementations() {
    use p256::ecdsa::signature::Signer;
    let signal: p256::ecdsa::Signature = p256_sk().sign(SIGNING.as_bytes());
    method("ES256")
        .verify(SIGNING, &jwt::encode_segment(&signal.to_bytes()), &ec_public("P-256"))
        .unwrap();
    let signal: p384::ecdsa::Signature = p384_sk().sign(SIGNING.as_bytes());
    method("ES384")
        .verify(SIGNING, &jwt::encode_segment(&signal.to_bytes()), &ec_public("P-384"))
        .unwrap();
    let signal: p521::ecdsa::Signature = crate::keys::p521_sk().sign(SIGNING.as_bytes());
    method("ES512")
        .verify(SIGNING, &jwt::encode_segment(&signal.to_bytes()), &ec_public("P-521"))
        .unwrap();
}

#[test]
fn ecdsa_verify_rejects_bad_signatures_and_keys() {
    let signing_method = method("ES256");
    let key = ec_public("P-256");
    let signal = signing_method.sign(SIGNING, &ec_private("P-256")).unwrap();
    let mut raw = jwt::decode_segment(&signal).unwrap();
    let wrong_len = jwt::encode_segment(&raw[..63]);
    assert_eq!(
        signing_method.verify(SIGNING, &wrong_len, &key).unwrap_err().to_string(),
        "crypto/ecdsa: verification error"
    );
    assert!(signing_method.verify(SIGNING, "!!!", &key).is_err());
    raw[10] ^= 1;
    assert!(signing_method.verify(SIGNING, &jwt::encode_segment(&raw), &key).is_err());
    let zero = jwt::encode_segment(&[0u8; 64]);
    assert!(signing_method.verify(SIGNING, &zero, &key).is_err(), "r = s = 0 is not a signature");
    assert_eq!(
        signing_method.verify(SIGNING, &signal, &1u8).unwrap_err().to_string(),
        "key is of invalid type"
    );
    assert!(signing_method.verify(SIGNING, &signal, &EcdsaPublicKey::Invalid).is_err());
    assert!(signing_method.verify(SIGNING, &signal, &ec_public("P-384")).is_err(), "curve mismatch");
    let long = method("ES384").sign(SIGNING, &ec_private("P-384")).unwrap();
    assert!(
        method("ES384").verify(SIGNING, &long, &key).is_err(),
        "r and s do not fit the P-256 field"
    );
}

#[test]
fn ecdsa_sign_checks_key_type_hash_and_curve() {
    let signing_method = method("ES256");
    assert_eq!(signing_method.sign(SIGNING, &1u8).unwrap_err().to_string(), "key is of invalid type");
    assert_eq!(
        signing_method.sign(SIGNING, &ec_public("P-256")).unwrap_err().to_string(),
        "key is of invalid type"
    );
    assert_eq!(
        signing_method.sign(SIGNING, &ec_private("P-384")).unwrap_err().to_string(),
        "key is invalid",
        "curve mismatch"
    );
}

#[test]
fn ecdsa_with_an_unsupported_hash_is_unavailable() {
    let bad = jwt::SigningMethodECDSA {
        name: "ESX".into(),
        hash: crypto::Hash(42),
        key_size: 32,
        curve_bits: 256,
    };
    let unavailable = "the requested hash function is unavailable";
    assert_eq!(
        bad.sign(SIGNING, &ec_private("P-256")).unwrap_err().to_string(),
        unavailable
    );
    assert_eq!(
        bad.verify(SIGNING, &b64(&[1u8; 64]), &ec_public("P-256"))
            .unwrap_err()
            .to_string(),
        unavailable
    );
    assert_eq!(bad.alg(), "ESX");
    assert_eq!(SigningMethod::alg(&bad), "ESX");
    assert_eq!(bad.clone_arc().alg(), "ESX");
}

#[test]
fn ecdsa_refuses_digests_shorter_than_half_the_field_size() {
    // ES256 hashes to 32 bytes; a P-521 key needs at least 33.
    let error = method("ES256").sign(SIGNING, &ec_private("P-521")).unwrap_err();
    assert!(!error.to_string().is_empty());
    // SHA-1 (20 bytes) is below half of the P-384 field size (24).
    let weak = jwt::SigningMethodECDSA {
        name: "ESW".into(),
        hash: crypto::SHA1,
        key_size: 48,
        curve_bits: 384,
    };
    assert!(weak.sign(SIGNING, &ec_private("P-384")).is_err());
    let ok = jwt::SigningMethodECDSA {
        name: "ESW".into(),
        hash: crypto::SHA1,
        key_size: 32,
        curve_bits: 256,
    };
    let signal = ok.sign(SIGNING, &ec_private("P-256")).unwrap();
    ok.verify(SIGNING, &signal, &ec_public("P-256")).unwrap();
}

#[test]
fn ecdsa_public_keys_from_affine_coordinates() {
    for curve in ["P-256", "P-384", "P-521"] {
        let (x, y) = ec_xy(curve);
        let alg = match curve {
            "P-256" => "ES256",
            "P-384" => "ES384",
            _ => "ES512",
        };
        let signal = method(alg).sign(SIGNING, &ec_private(curve)).unwrap();
        let key = EcdsaPublicKey::from_xy(curve, &x, &y);
        method(alg)
            .verify(SIGNING, &signal, &key)
            .unwrap_or_else(|error| panic!("{curve}: {error}"));
        let mut padded_x = vec![0, 0];
        padded_x.extend_from_slice(&x);
        let padded = EcdsaPublicKey::from_xy(curve, &padded_x, &y);
        method(alg)
            .verify(SIGNING, &signal, &padded)
            .expect("leading zeros are ignored");
    }
}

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
    let signing_method = method("EdDSA");
    let ours = signing_method.sign(SIGNING, &ed_sk()).unwrap();
    assert_eq!(
        ours,
        jwt::encode_segment(&ed_sk().sign(SIGNING.as_bytes()).to_bytes()),
        "Ed25519 is deterministic"
    );
    signing_method.verify(SIGNING, &ours, &ed_sk().verifying_key()).unwrap();
    signing_method.verify(
        SIGNING,
        &ours,
        &PublicKey::Ed25519(ed_sk().verifying_key().to_bytes().to_vec()),
    )
    .unwrap();
}

#[test]
fn eddsa_rfc8037_vector() {
    // RFC 8037 appendix A.4: Ed25519 signing of the JWS "eyJhbGciOiJFZERTQSJ9.RXhhbXBsZSBvZiBFZDI1NTE5IHNpZ25pbmc".
    let segment = jwt::decode_segment("nWGxne_9WmC6hEr0kuwsxERJxWl7MmkZcDusAxyuf2A").unwrap();
    let x = jwt::decode_segment("11qYAYKxCrfVS_7TyWQHOg7hcvPapiMlrwIaaPcHURo").unwrap();
    let sk = ed25519_dalek::SigningKey::from_bytes(segment.as_slice().try_into().unwrap());
    assert_eq!(sk.verifying_key().to_bytes().to_vec(), x);
    let input = "eyJhbGciOiJFZERTQSJ9.RXhhbXBsZSBvZiBFZDI1NTE5IHNpZ25pbmc";
    let want = "hgyY0il_MGCjP0JzlnLWG1PPOt7-09PGcvMg3AIbQR6dWbhijcNR4ki4iylGjg5BhVsPt9g7sVvpAr_MuM0KAg";
    assert_eq!(method("EdDSA").sign(input, &sk).unwrap(), want);
}

#[test]
fn eddsa_rejects_bad_input() {
    let signing_method = method("EdDSA");
    let vk = ed_sk().verifying_key();
    let signal = signing_method.sign(SIGNING, &ed_sk()).unwrap();
    assert_eq!(
        signing_method.verify(SIGNING, &signal, &1u8).unwrap_err().to_string(),
        "key is of invalid type"
    );
    assert_eq!(signing_method.sign(SIGNING, &vk).unwrap_err().to_string(), "key is of invalid type");
    assert!(signing_method.verify(SIGNING, "!!!", &vk).is_err());
}

#[test]
fn eddsa_verification_failures_share_one_error() {
    let signing_method = method("EdDSA");
    let vk = ed_sk().verifying_key();
    let signal = signing_method.sign(SIGNING, &ed_sk()).unwrap();
    let verification = "ed25519: verification error";
    assert_eq!(
        signing_method.verify("other.input", &signal, &vk).unwrap_err().to_string(),
        verification
    );
    assert_eq!(
        signing_method.verify(SIGNING, &b64(&[0u8; 63]), &vk).unwrap_err().to_string(),
        verification
    );
    assert_eq!(
        signing_method.verify(SIGNING, &signal, &PublicKey::Ed25519(vec![1, 2, 3]))
            .unwrap_err()
            .to_string(),
        verification
    );
    let off_curve = (0..=255u8)
        .map(|byte| [byte; 32])
        .find(|k| ed25519_dalek::VerifyingKey::from_bytes(k).is_err())
        .unwrap();
    assert_eq!(
        signing_method.verify(SIGNING, &signal, &PublicKey::Ed25519(off_curve.to_vec()))
            .unwrap_err()
            .to_string(),
        verification
    );
    assert_eq!(signing_method.clone_arc().alg(), "EdDSA");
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
