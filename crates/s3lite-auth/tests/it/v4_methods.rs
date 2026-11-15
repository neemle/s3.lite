//! `jwt_v4`: hashes, the signing method registry, HMAC and the base64 segments.
use crate::common::{b64, hs_sum};
use s3lite_auth::jwt_v4::{self as jwt, crypto, SigningMethod};
use std::any::Any;
use std::sync::Arc;

fn method(alg: &str) -> Arc<dyn SigningMethod> {
    jwt::GetSigningMethod(alg).unwrap_or_else(|| panic!("{alg} is registered"))
}

#[test]
fn error_constants_have_the_go_texts() {
    let table = [
        (jwt::ErrInvalidKey, "key is invalid"),
        (jwt::ErrInvalidKeyType, "key is of invalid type"),
        (jwt::ErrHashUnavailable, "the requested hash function is unavailable"),
        (jwt::ErrSignatureInvalid, "signature is invalid"),
        (jwt::ErrECDSAVerification, "crypto/ecdsa: verification error"),
        (jwt::ErrNotECPublicKey, "key is not a valid ECDSA public key"),
        (jwt::ErrNotECPrivateKey, "key is not a valid ECDSA private key"),
        (jwt::ErrNotRSAPublicKey, "key is not a valid RSA public key"),
        (jwt::ErrNotRSAPrivateKey, "key is not a valid RSA private key"),
        (jwt::ErrTokenMalformed, "token is malformed"),
        (jwt::ErrTokenUnverifiable, "token is unverifiable"),
        (jwt::ErrTokenSignatureInvalid, "token signature is invalid"),
        (jwt::ErrTokenExpired, "token is expired"),
        (jwt::ErrTokenNotValidYet, "token is not valid yet"),
        (jwt::ErrTokenUsedBeforeIssued, "token used before issued"),
        (jwt::ErrEd25519Verification, "ed25519: verification error"),
    ];
    for (e, text) in table {
        assert_eq!(e.to_string(), text);
        assert_eq!(e.0, text);
    }
}

#[test]
fn validation_flags_are_the_go_bit_positions() {
    let flags = [
        jwt::ValidationErrorMalformed,
        jwt::ValidationErrorUnverifiable,
        jwt::ValidationErrorSignatureInvalid,
        jwt::ValidationErrorAudience,
        jwt::ValidationErrorExpired,
        jwt::ValidationErrorIssuedAt,
        jwt::ValidationErrorIssuer,
        jwt::ValidationErrorNotValidYet,
        jwt::ValidationErrorId,
        jwt::ValidationErrorClaimsInvalid,
    ];
    for (i, f) in flags.iter().enumerate() {
        assert_eq!(*f, 1 << i);
    }
}

#[test]
fn validation_error_accessors() {
    let mut e = jwt::NewValidationError("boom", jwt::ValidationErrorExpired | jwt::ValidationErrorIssuer);
    assert_eq!((e.Error().as_str(), e.to_string().as_str()), ("boom", "boom"));
    assert!(e.Is(jwt::ValidationErrorExpired) && e.Is(jwt::ValidationErrorIssuer));
    assert!(!e.Is(jwt::ValidationErrorMalformed) && !e.valid());
    e.Inner = Some(anyhow::anyhow!("inner wins"));
    assert_eq!(e.Error(), "inner wins");
    let d = jwt::ValidationError::default();
    assert!(d.valid());
    assert_eq!(d.Error(), "token is invalid");
}

#[test]
fn hash_availability_and_sizes() {
    let table = [(1u8, 20), (2, 32), (3, 48), (4, 64), (5, 32), (6, 48), (7, 64)];
    for (id, size) in table {
        let h = crypto::Hash(id);
        assert!(h.Available(), "{id}");
        assert_eq!(h.Size(), size, "{id}");
        assert_eq!(h.Sum(b"abc").unwrap().len(), size, "{id}");
    }
    for id in [0u8, 8, 255] {
        let h = crypto::Hash(id);
        assert!(!h.Available());
        assert_eq!((h.Size(), h.Sum(b"abc")), (0, None));
    }
}

#[test]
fn hash_sums_match_reference_vectors() {
    let hex_of = |h: crypto::Hash| hex::encode(h.Sum(b"abc").unwrap());
    assert_eq!(hex_of(crypto::SHA1), "a9993e364706816aba3e25717850c26c9cd0d89d");
    assert_eq!(
        hex_of(crypto::SHA256),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        hex_of(crypto::SHA3_256),
        "3a985da74fe225b2045c172d6bd390bd855f086e3e9d525b46bfe24511431532"
    );
    let sha512 = hex_of(crypto::SHA512);
    assert!(sha512.starts_with("ddaf35a193617aba") && sha512.ends_with("a54ca49f"));
    assert_eq!(hex_of(crypto::SHA384).len(), 96);
    assert_eq!(hex_of(crypto::SHA3_384).len(), 96);
    assert_eq!(hex_of(crypto::SHA3_512).len(), 128);
}

#[test]
fn registry_knows_every_builtin_algorithm() {
    let algs = jwt::GetAlgorithms();
    let mut sorted = algs.clone();
    sorted.sort();
    assert_eq!(algs, sorted, "GetAlgorithms is sorted");
    for a in [
        "EdDSA", "ES256", "ES384", "ES512", "HS256", "HS384", "HS512", "RS256", "RS384", "RS512",
    ] {
        assert!(algs.iter().any(|x| x == a), "{a}");
        assert_eq!(method(a).Alg(), a);
    }
    assert!(jwt::GetSigningMethod("nope").is_none());
    assert!(jwt::GetSigningMethod("none").is_none());
}

#[test]
fn the_static_method_instances_carry_their_parameters() {
    assert_eq!(
        (jwt::SigningMethodHS256.Name.as_str(), jwt::SigningMethodHS256.Hash),
        ("HS256", crypto::SHA256)
    );
    assert_eq!(jwt::SigningMethodHS384.Hash, crypto::SHA384);
    assert_eq!(jwt::SigningMethodHS512.Hash, crypto::SHA512);
    assert_eq!(
        (jwt::SigningMethodRS256.Name.as_str(), jwt::SigningMethodRS384.Hash),
        ("RS256", crypto::SHA384)
    );
    assert_eq!(jwt::SigningMethodRS512.Hash, crypto::SHA512);
    let es = [
        &*jwt::SigningMethodES256,
        &*jwt::SigningMethodES384,
        &*jwt::SigningMethodES512,
    ];
    assert_eq!(es.map(|m| (m.KeySize, m.CurveBits)), [(32, 256), (48, 384), (66, 521)]);
    assert_eq!(es.map(|m| m.Hash), [crypto::SHA256, crypto::SHA384, crypto::SHA512]);
    assert_eq!(SigningMethod::Alg(&jwt::SigningMethodEdDSA), "EdDSA");
}

#[derive(Debug, Clone)]
struct Constant;

impl SigningMethod for Constant {
    fn Verify(&self, signing: &str, signature: &str, _key: &dyn Any) -> anyhow::Result<()> {
        anyhow::ensure!(
            signature == format!("sig-of-{}", signing.len()),
            "bad constant signature"
        );
        Ok(())
    }
    fn Sign(&self, signing: &str, _key: &dyn Any) -> anyhow::Result<String> {
        Ok(format!("sig-of-{}", signing.len()))
    }
    fn Alg(&self) -> String {
        "X-CONSTANT".into()
    }
    fn clone_arc(&self) -> Arc<dyn SigningMethod> {
        Arc::new(self.clone())
    }
}

#[test]
fn custom_methods_can_be_registered_and_used_by_the_parser() {
    jwt::RegisterSigningMethod("X-CONSTANT", Box::new(|| Arc::new(Constant) as Arc<dyn SigningMethod>));
    assert!(jwt::GetAlgorithms().contains(&"X-CONSTANT".to_string()));
    let tok = jwt::New(&*method("X-CONSTANT")).SignedString(Vec::<u8>::new()).unwrap();
    let (parsed, claims) = jwt::Parse(&tok, |_| Ok(Vec::<u8>::new())).unwrap();
    assert!(parsed.Valid && claims.is_empty());
    assert_eq!(parsed.Method.unwrap().Alg(), "X-CONSTANT");
    let forged = format!("{}.tampered", tok.rsplit_once('.').unwrap().0);
    assert!(jwt::Parse(&forged, |_| Ok(Vec::<u8>::new())).is_err());
}

#[test]
fn hmac_signatures_match_the_reference_for_every_key_spelling() {
    let key = b"hmac-test-key".to_vec();
    for alg in ["HS256", "HS384", "HS512"] {
        let m = method(alg);
        let signing = "header.payload";
        let want = b64(&hs_sum(alg, &key, signing.as_bytes()));
        let keys: Vec<Box<dyn Any>> = vec![
            Box::new(key.clone()),
            Box::new(String::from_utf8(key.clone()).unwrap()),
            Box::new(key.clone().into_boxed_slice()),
            Box::new(&b"hmac-test-key"[..]),
        ];
        for k in &keys {
            assert_eq!(m.Sign(signing, k.as_ref()).unwrap(), want, "{alg}");
            m.Verify(signing, &want, k.as_ref()).unwrap();
        }
    }
}

#[test]
fn hmac_verify_rejects_bad_input() {
    let m = method("HS256");
    let key = b"k".to_vec();
    let good = m.Sign("a.b", &key).unwrap();
    m.Verify("a.b", &good, &key).unwrap();
    assert_eq!(
        m.Verify("a.c", &good, &key).unwrap_err().to_string(),
        "signature is invalid"
    );
    assert!(m.Verify("a.b", &b64(b"short"), &key).is_err());
    assert!(m.Verify("a.b", "!!!", &key).is_err());
    assert_eq!(
        m.Verify("a.b", &good, &42u32).unwrap_err().to_string(),
        "key is of invalid type"
    );
    assert_eq!(m.Sign("a.b", &42u32).unwrap_err().to_string(), "key is of invalid type");
    let other = method("HS384").Sign("a.b", &key).unwrap();
    assert!(m.Verify("a.b", &other, &key).is_err());
}

#[test]
fn hmac_with_an_unsupported_hash_is_unavailable() {
    let key = b"k".to_vec();
    for hash in [crypto::Hash(99), crypto::SHA1, crypto::SHA3_256] {
        let m = jwt::SigningMethodHMAC {
            Name: "HSX".into(),
            Hash: hash,
        };
        assert_eq!(
            m.Sign("a.b", &key).unwrap_err().to_string(),
            "the requested hash function is unavailable"
        );
        let sig = b64(b"anything");
        assert_eq!(
            m.Verify("a.b", &sig, &key).unwrap_err().to_string(),
            "the requested hash function is unavailable"
        );
        assert_eq!(m.Alg(), "HSX");
    }
}

#[test]
fn hmac_methods_clone_into_arcs() {
    let m = jwt::SigningMethodHS512.clone();
    let arc = SigningMethod::clone_arc(&m);
    assert_eq!(arc.Alg(), "HS512");
    assert_eq!(m.Alg(), "HS512");
    assert_eq!(SigningMethod::Alg(&m), "HS512");
}

#[test]
fn segments_are_unpadded_base64url() {
    assert_eq!(jwt::EncodeSegment(&[0xfb, 0xff, 0xfe]), "-__-");
    assert_eq!(jwt::EncodeSegment(b""), "");
    assert_eq!(jwt::DecodeSegment("-__-").unwrap(), vec![0xfb, 0xff, 0xfe]);
    assert_eq!(
        jwt::DecodeSegment("aGk=").unwrap(),
        b"hi",
        "trailing padding is tolerated"
    );
    assert_eq!(jwt::DecodeSegment("aGk").unwrap(), b"hi");
    assert!(jwt::DecodeSegment("a b").is_err());
    assert!(
        jwt::DecodeSegment("+/+/").is_err(),
        "the standard alphabet is not accepted"
    );
}

#[test]
fn into_key_accepts_the_common_spellings() {
    use jwt::IntoKey;
    let expect = b"secret".to_vec();
    let boxed: Vec<Box<dyn Any + Send + Sync>> = vec![
        (&b"secret"[..]).into_key(),
        (&expect).into_key(),
        expect.clone().into_key(),
        "secret".into_key(),
        String::from("secret").into_key(),
        (&String::from("secret")).into_key(),
        b"secret".into_key(),
    ];
    for b in boxed {
        assert_eq!(b.downcast_ref::<Vec<u8>>().unwrap(), &expect);
    }
    let passthrough: Box<dyn Any + Send + Sync> = Box::new(5u8);
    assert_eq!(passthrough.into_key().downcast_ref::<u8>(), Some(&5));
    assert!(crate::keys::rsa_a().clone().into_key().is::<rsa::RsaPrivateKey>());
    assert!(rsa::RsaPublicKey::from(crate::keys::rsa_a())
        .into_key()
        .is::<rsa::RsaPublicKey>());
}
