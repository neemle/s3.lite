use super::*;
use crate::internal::jwt_v4;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use p256::elliptic_curve::sec1::ToSec1Point as _;

#[test]
fn a_published_rsa_key_keeps_its_modulus_and_exponent_for_verification() {
    let fixtures: serde_json::Value =
        serde_json::from_str(include_str!("../../../../../tests/fixtures/reference_jwt/tokens.json")).unwrap();
    let key: JWKS = serde_json::from_value(fixtures[0]["jwks"]["keys"][0].clone()).unwrap();
    let decoded = key.decode_public_key().unwrap();

    let CryptoPublicKey::Rsa { n, public_exponent } = &decoded else {
        panic!("expected an RSA key")
    };
    assert_eq!(URL_SAFE_NO_PAD.encode(n.to_bytes_be()), key.n);
    assert_eq!(*public_exponent, 65_537);
    assert!(matches!(decoded.to_jwt_key(), jwt_v4::PublicKey::Rsa(_)));
}

#[test]
fn a_curve_key_passes_both_coordinates_to_the_verifier() {
    let secret = p256::SecretKey::from_slice(&[7; 32]).unwrap();
    let point = secret.public_key().to_sec1_point(false);
    let key = JWKS {
        kty: "EC".into(),
        crv: "P-256".into(),
        x: URL_SAFE_NO_PAD.encode(point.x().unwrap()),
        y: URL_SAFE_NO_PAD.encode(point.y().unwrap()),
        ..Default::default()
    };
    let decoded = key.decode_public_key().unwrap();

    let CryptoPublicKey::Ecdsa { curve, x, y } = &decoded else {
        panic!("expected an EC key")
    };
    assert_eq!(curve, "P-256");
    assert_eq!(x, &BigUint::from_bytes_be(point.x().unwrap()));
    assert_eq!(y, &BigUint::from_bytes_be(point.y().unwrap()));
    assert!(matches!(decoded.to_jwt_key(), jwt_v4::PublicKey::Ecdsa(_)));
}

#[test]
fn an_octet_key_keeps_the_ed25519_public_bytes() {
    let verifying = ed25519_dalek::SigningKey::from_bytes(&[9; 32]).verifying_key();
    let key = JWKS {
        kty: "OKP".into(),
        alg: "EdDSA".into(),
        crv: "Ed25519".into(),
        x: URL_SAFE_NO_PAD.encode(verifying.to_bytes()),
        ..Default::default()
    };

    let key = key.decode_public_key().unwrap().to_jwt_key();

    let jwt_v4::PublicKey::Ed25519(bytes) = key else {
        panic!("expected an Ed25519 key")
    };
    assert_eq!(bytes, verifying.to_bytes());
}

#[test]
fn a_discovery_key_set_rejects_missing_members_unsupported_curves_and_bad_base64() {
    for (json, expected) in [
        (r#"{"kty":"RSA","n":"AQ"}"#, "malformed JWK RSA key"),
        (r#"{"kty":"RSA","n":"+","e":"AQAB"}"#, "malformed JWK RSA key"),
        (r#"{"kty":"EC","crv":"P-256","x":"AQ"}"#, "malformed JWK EC key"),
        (r#"{"kty":"EC","x":"AQ","y":"Ag"}"#, "malformed JWK EC key"),
        (r#"{"kty":"EC","crv":"P-256","y":"Ag"}"#, "malformed JWK EC key"),
        (
            r#"{"kty":"EC","crv":"secp256k1","x":"AQ","y":"Ag"}"#,
            "Unknown curve type: secp256k1",
        ),
        (
            r#"{"kty":"EC","crv":"P-256","x":"=!","y":"Ag"}"#,
            "malformed JWK EC key",
        ),
        (
            r#"{"kty":"OKP","crv":"Ed25519","alg":"EdDSA","x":"=!"}"#,
            "malformed JWK EC key",
        ),
        (r#"{"kty":"oct","k":"AQ"}"#, "Unknown JWK key type oct"),
        (r#"{"kty":"OKP","alg":"EdDSA","crv":"Ed448","x":"AQ"}"#, "Unknown JWK key type OKP"),
        (r#"{"kty":"OKP","alg":"EdDSA","crv":"Ed25519"}"#, "Unknown JWK key type OKP"),
    ] {
        let parsed: JWKS = serde_json::from_str(json).unwrap();
        assert_eq!(parsed.decode_public_key().unwrap_err().to_string(), expected);
    }
}

#[test]
fn an_unusable_rsa_public_key_cannot_be_used_by_the_verifier() {
    let key: JWKS = serde_json::from_str(r#"{"kty":"RSA","n":"AQ","e":"AQ"}"#).unwrap();
    let key = key.decode_public_key().unwrap().to_jwt_key();
    assert!(matches!(key, jwt_v4::PublicKey::Ecdsa(jwt_v4::EcdsaPublicKey::Invalid)));
}
