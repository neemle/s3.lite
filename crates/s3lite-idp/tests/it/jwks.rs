//! Decoding of JSON Web Keys into public keys.
use base64::Engine as _;
use s3lite_idp::internal::config::identity::openid::{CryptoPublicKey, JWKS};

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn key(kty: &str) -> JWKS {
    JWKS { kty: kty.into(), ..Default::default() }
}

#[test]
fn rsa_keys_need_a_modulus_and_an_exponent() {
    let key = JWKS { n: b64(&[0xc3, 0x01, 0x23]), public_exponent: b64(&[1, 0, 1]), ..key("RSA") };
    match key.decode_public_key().unwrap() {
        CryptoPublicKey::Rsa { n, public_exponent } => assert_eq!((n.to_bytes_be(), public_exponent), (vec![0xc3, 1, 0x23], 65_537)),
        other => panic!("{other:?}"),
    }
    for (n, entry) in [("", "AQAB"), ("AQAB", ""), ("!", "AQAB"), ("AQAB", "!")] {
        let broken = JWKS { n: n.into(), public_exponent: entry.into(), ..self::key("RSA") };
        assert_eq!(broken.decode_public_key().unwrap_err().to_string(), "malformed JWK RSA key", "n={n:?} e={entry:?}");
    }
}

#[test]
fn an_exponent_beyond_sixty_four_bits_decodes_as_zero_and_never_verifies() {
    let huge = JWKS { n: b64(&[0xc3, 0x01, 0x23]), public_exponent: b64(&[1; 12]), ..key("RSA") };
    match huge.decode_public_key().unwrap() {
        CryptoPublicKey::Rsa { public_exponent, .. } => assert_eq!(public_exponent, 0),
        other => panic!("{other:?}"),
    }
}

#[test]
fn ec_keys_need_a_known_curve_and_both_coordinates() {
    for curve in ["P-224", "P-256", "P-384", "P-521"] {
        let ec = JWKS { crv: curve.into(), x: b64(&[1, 2]), y: b64(&[3, 4]), ..key("EC") };
        match ec.decode_public_key().unwrap() {
            CryptoPublicKey::Ecdsa { curve: decoded, x, y } => assert_eq!((decoded.as_str(), x.to_bytes_be(), y.to_bytes_be()), (curve, vec![1, 2], vec![3, 4])),
            other => panic!("{other:?}"),
        }
    }
    let incomplete = |crv: &str, x: &str, y: &str| JWKS { crv: crv.into(), x: x.into(), y: y.into(), ..key("EC") }.decode_public_key().unwrap_err().to_string();
    assert_eq!(incomplete("", "AQ", "AQ"), "malformed JWK EC key");
    assert_eq!(incomplete("P-256", "", "AQ"), "malformed JWK EC key");
    assert_eq!(incomplete("P-256", "AQ", ""), "malformed JWK EC key");
    assert_eq!(incomplete("P-256", "!", "AQ"), "malformed JWK EC key");
    assert_eq!(incomplete("P-256", "AQ", "!"), "malformed JWK EC key");
    assert_eq!(incomplete("secp256k1", "AQ", "AQ"), "Unknown curve type: secp256k1");
}

#[test]
fn ed25519_keys_are_recognized_by_algorithm_and_curve_not_by_key_type() {
    let okp = JWKS { alg: "EdDSA".into(), crv: "Ed25519".into(), x: b64(&[7; 32]), ..key("OKP") };
    match okp.decode_public_key().unwrap() {
        CryptoPublicKey::Ed25519(bytes) => assert_eq!(bytes, vec![7; 32]),
        other => panic!("{other:?}"),
    }
    let bad_x = JWKS { x: "!".into(), ..JWKS { alg: "EdDSA".into(), crv: "Ed25519".into(), ..key("OKP") } };
    assert_eq!(bad_x.decode_public_key().unwrap_err().to_string(), "malformed JWK EC key");
    // anything else is an unknown key type
    for unknown in [key("oct"), JWKS { alg: "EdDSA".into(), crv: "Ed25519".into(), ..key("OKP") }, JWKS { alg: "RS256".into(), crv: "Ed25519".into(), x: "AQ".into(), ..key("OKP") }, JWKS { alg: "EdDSA".into(), crv: "X25519".into(), x: "AQ".into(), ..key("OKP") }] {
        assert_eq!(unknown.decode_public_key().unwrap_err().to_string(), format!("Unknown JWK key type {}", unknown.kty));
    }
}

#[test]
fn keys_convert_into_the_types_of_the_signature_verifiers() {
    use s3lite_auth::jwt_v4::{EcdsaPublicKey, PublicKey};
    let ec = CryptoPublicKey::Ecdsa { curve: "P-256".into(), x: 1u8.into(), y: 2u8.into() };
    assert!(matches!(ec.to_jwt_key(), PublicKey::Ecdsa(_)));
    assert!(matches!(CryptoPublicKey::Ed25519(vec![1; 32]).to_jwt_key(), PublicKey::Ed25519(bytes) if bytes == vec![1; 32]));
    // an RSA key that the library refuses is kept as a key that never verifies
    let unusable = CryptoPublicKey::Rsa { n: 3233u32.into(), public_exponent: 0 };
    assert!(matches!(unusable.to_jwt_key(), PublicKey::Ecdsa(EcdsaPublicKey::Invalid)));
}
