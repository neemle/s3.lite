//! JWT / JWKS verification (`internal/jwt_v4` + `internal/config/identity/openid` key handling) against tokens
//! signed by the Go code (golang-jwt/v4 + the server's own SHA3 signing methods). The fixture
//! `tests/fixtures/go_jwt/tokens.json` is produced by `scripts/go_oracle/go/jwtgen` (see `.check` notes in
//! scripts/go_oracle/features/oidc.sh): per algorithm a JWKS plus good, tampered, damaged, wrong-key and expired
//! tokens together with the verdicts of the Go parser. Rust must give the same verdict for every one of them.
use serde_json::Value;
use s3lite_idp::internal::config::identity::openid::{self, JWKS};
use s3lite_auth::jwt_v4 as jwt;
use std::collections::HashMap;

/// ValidMethods of `openid.Config.Validate` (Go source: internal/config/identity/openid/jwt.go).
const VALID_METHODS: [&str; 12] = [
    "RS256", "RS384", "RS512", "ES256", "ES384", "ES512", "RS3256", "RS3384", "RS3512", "ES3256", "ES3384", "ES3512",
];

fn setup() -> Vec<Value> {
    openid::ecdsa_sha3_contrib::init();
    openid::rsa_sha3_contrib::init();
    let raw = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_jwt/tokens.json")).unwrap();
    serde_json::from_str(&raw).unwrap()
}

/// keys of a JWKS document by kid, decoded the way the server does (JWKS.DecodePublicKey, then the jwt key type).
fn key_map(jwks: &Value) -> HashMap<String, jwt::PublicKey> {
    let set: JWKS = serde_json::from_value(jwks.clone()).unwrap();
    set.Keys
        .iter()
        .map(|k| (k.Kid.clone(), k.DecodePublicKey().expect("decode JWK").to_jwt_key()))
        .collect()
}

fn verify(tok: &str, keys: &HashMap<String, jwt::PublicKey>, methods: &[&str]) -> Result<(), String> {
    let mut p = jwt::Parser::default();
    p.ValidMethods = methods.iter().map(|s| s.to_string()).collect();
    let mut claims = jwt::MapClaims::new();
    let r = p.ParseWithClaims(tok, &mut claims, |t: &jwt::Token| {
        let kid = t.Header.get("kid").and_then(|v| v.as_str()).ok_or_else(|| anyhow::anyhow!("Invalid kid value"))?;
        keys.get(kid).cloned().ok_or_else(|| anyhow::anyhow!("No public key found for kid {}", kid))
    });
    match r {
        Ok(t) if t.Valid => Ok(()),
        Ok(_) => Err("invalid".into()),
        Err(e) => Err(e.to_string()),
    }
}

#[test]
fn go_signed_tokens_same_verdict_as_go() {
    let entries = setup();
    assert_eq!(entries.len(), 13, "12 Validate() algorithms + EdDSA");
    let mut good = 0;
    for e in &entries {
        let alg = e["alg"].as_str().unwrap();
        let keys = key_map(&e["jwks"]);
        for c in e["cases"].as_array().unwrap() {
            let name = c["name"].as_str().unwrap();
            let tok = c["token"].as_str().unwrap();
            // the server path (ValidMethods of Validate)
            let got = verify(tok, &keys, &VALID_METHODS);
            let want_ok = c["go_ok"].as_bool().unwrap();
            assert_eq!(got.is_ok(), want_ok, "{alg}/{name}: rust={got:?} go_error={}", c["go_error"]);
            if !want_ok {
                // same error text (Go's ValidationError prints the inner error)
                assert_eq!(got.unwrap_err(), c["go_error"].as_str().unwrap(), "{alg}/{name} error text");
            } else {
                good += 1;
            }
            // the library without a method list (EdDSA verifies here)
            let got = verify(tok, &keys, &[]);
            let want_ok = c["go_lib_ok"].as_bool().unwrap();
            assert_eq!(got.is_ok(), want_ok, "{alg}/{name} (no ValidMethods): rust={got:?} go_error={}", c["go_lib_error"]);
            if !want_ok {
                assert_eq!(got.unwrap_err(), c["go_lib_error"].as_str().unwrap(), "{alg}/{name} lib error text");
            }
        }
    }
    assert_eq!(good, 12, "every Validate() algorithm accepts its good token");
}

#[test]
fn eddsa_verifies_in_library_but_is_not_a_validate_method() {
    // Go: jp.ValidMethods has no EdDSA, so an EdDSA ID token is rejected by openid Validate even though the
    // JWK (kty OKP, alg EdDSA, crv Ed25519) decodes. The Rust port keeps exactly that.
    let entries = setup();
    let e = entries.iter().find(|e| e["alg"] == "EdDSA").unwrap();
    let keys = key_map(&e["jwks"]);
    let good = e["cases"][0]["token"].as_str().unwrap();
    assert_eq!(verify(good, &keys, &VALID_METHODS).unwrap_err(), "signing method EdDSA is invalid");
    verify(good, &keys, &[]).expect("EdDSA token verifies without a method list");
}

#[test]
fn sign_and_verify_roundtrip_ecdsa_eddsa_sha3() {
    setup();
    let claims: jwt::MapClaims = serde_json::from_str(r#"{"sub":"x","exp":4102444800}"#).unwrap();
    let mut rng = rand::rng();

    // ES256 / ES3256 on P-256
    let sk = <p256::ecdsa::SigningKey as p256::elliptic_curve::Generate>::generate_from_rng(&mut rng);
    let pt = sk.verifying_key().to_sec1_point(false);
    let pubk = jwt::PublicKey::Ecdsa(jwt::EcdsaPublicKey::FromXY("P-256", pt.x().unwrap(), pt.y().unwrap()));
    for alg in ["ES256", "ES3256"] {
        let m = jwt::GetSigningMethod(alg).unwrap();
        let tok = jwt::NewWithClaims(&*m, &claims).SignedString(Box::new(jwt::EcdsaPrivateKey::P256(sk.clone())) as Box<dyn std::any::Any + Send + Sync>).unwrap();
        let mut p = jwt::Parser::default();
        let mut c = jwt::MapClaims::new();
        p.ParseWithClaims(&tok, &mut c, |_t: &jwt::Token| Ok(pubk.clone())).unwrap();
        // a P-256 signature does not verify as ES384 (signature length)
        let m384 = jwt::GetSigningMethod("ES384").unwrap();
        assert!(m384.Verify(tok.rsplit_once('.').unwrap().0, tok.rsplit_once('.').unwrap().1, &pubk).is_err());
    }

    // ES384 / ES3384 on P-384
    let sk = <p384::ecdsa::SigningKey as p384::elliptic_curve::Generate>::generate_from_rng(&mut rng);
    let pt = sk.verifying_key().to_sec1_point(false);
    let pubk = jwt::PublicKey::Ecdsa(jwt::EcdsaPublicKey::FromXY("P-384", pt.x().unwrap(), pt.y().unwrap()));
    for alg in ["ES384", "ES3384"] {
        let m = jwt::GetSigningMethod(alg).unwrap();
        let tok = jwt::NewWithClaims(&*m, &claims).SignedString(Box::new(jwt::EcdsaPrivateKey::P384(sk.clone())) as Box<dyn std::any::Any + Send + Sync>).unwrap();
        let mut p = jwt::Parser::default();
        let mut c = jwt::MapClaims::new();
        p.ParseWithClaims(&tok, &mut c, |_t: &jwt::Token| Ok(pubk.clone())).unwrap();
    }

    // ES512 / ES3512 on P-521
    let sk = <p521::ecdsa::SigningKey as p521::elliptic_curve::Generate>::generate_from_rng(&mut rng);
    let pt = p521::ecdsa::VerifyingKey::from(&sk).to_sec1_point(false);
    let pubk = jwt::PublicKey::Ecdsa(jwt::EcdsaPublicKey::FromXY("P-521", pt.x().unwrap(), pt.y().unwrap()));
    for alg in ["ES512", "ES3512"] {
        let m = jwt::GetSigningMethod(alg).unwrap();
        let tok = jwt::NewWithClaims(&*m, &claims).SignedString(Box::new(jwt::EcdsaPrivateKey::P521(sk.clone())) as Box<dyn std::any::Any + Send + Sync>).unwrap();
        let mut p = jwt::Parser::default();
        let mut c = jwt::MapClaims::new();
        p.ParseWithClaims(&tok, &mut c, |_t: &jwt::Token| Ok(pubk.clone())).unwrap();
    }

    // EdDSA
    let sk = ed25519_dalek::SigningKey::from_bytes(&rand::random::<[u8; 32]>());
    let m = jwt::GetSigningMethod("EdDSA").unwrap();
    let tok = jwt::NewWithClaims(&*m, &claims).SignedString(Box::new(sk.clone()) as Box<dyn std::any::Any + Send + Sync>).unwrap();
    let pubk = jwt::PublicKey::Ed25519(sk.verifying_key().to_bytes().to_vec());
    let mut p = jwt::Parser::default();
    let mut c = jwt::MapClaims::new();
    p.ParseWithClaims(&tok, &mut c, |_t: &jwt::Token| Ok(pubk.clone())).unwrap();
}

#[test]
fn key_type_mismatch_and_jwks_decoding() {
    let entries = setup();
    let by_alg = |a: &str| entries.iter().find(|e| e["alg"] == a).unwrap();
    // an RS256 token checked against an EC key is "key is of invalid type" like Go
    let rs = by_alg("RS256")["cases"][0]["token"].as_str().unwrap().to_string();
    let ec_keys = key_map(&by_alg("ES256")["jwks"]);
    let rs_kid = by_alg("RS256")["kid"].as_str().unwrap().to_string();
    let ec_key = ec_keys.values().next().unwrap().clone();
    let mut keys = HashMap::new();
    keys.insert(rs_kid, ec_key);
    assert_eq!(verify(&rs, &keys, &VALID_METHODS).unwrap_err(), "key is of invalid type");

    // key rotation: a JWKS with several keys, selected by kid
    let mut all = Vec::new();
    for e in &entries {
        all.extend(e["jwks"]["keys"].as_array().unwrap().iter().cloned());
    }
    let doc = serde_json::json!({ "keys": all });
    let keys = key_map(&doc);
    assert_eq!(keys.len(), 13);
    for e in &entries {
        let c = &e["cases"][0];
        let r = verify(c["token"].as_str().unwrap(), &keys, &VALID_METHODS);
        assert_eq!(r.is_ok(), c["go_ok"].as_bool().unwrap(), "{}", e["alg"]);
    }
    // unknown kid
    let bad = verify(&rs, &HashMap::new(), &VALID_METHODS).unwrap_err();
    assert!(bad.contains("No public key found for kid"), "{bad}");

    // JWKS decoding errors (texts of Go)
    let dec = |j: &str| serde_json::from_str::<JWKS>(j).unwrap().DecodePublicKey().map(|_| ()).map_err(|e| e.to_string());
    assert_eq!(dec(r#"{"kty":"EC","crv":"P-256","x":"AA"}"#).unwrap_err(), "malformed JWK EC key");
    assert_eq!(dec(r#"{"kty":"EC","crv":"P-999","x":"AA","y":"AA"}"#).unwrap_err(), "Unknown curve type: P-999");
    assert_eq!(dec(r#"{"kty":"RSA","e":"AQAB"}"#).unwrap_err(), "malformed JWK RSA key");
    assert_eq!(dec(r#"{"kty":"OKP","crv":"Ed25519","x":"AA"}"#).unwrap_err(), "Unknown JWK key type OKP");
    dec(r#"{"kty":"OKP","alg":"EdDSA","crv":"Ed25519","x":"AA"}"#).unwrap();
}
