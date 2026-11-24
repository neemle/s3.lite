//! `jwt_v4`: hashes, the signing method registry, HMAC and the base64 segments.
use crate::it_tests::common::{b64, hs_sum, parse_text};
use crate::jwt_v4::{self as jwt, crypto, SigningMethod};
use std::any::Any;
use std::sync::Arc;

fn method(alg: &str) -> Arc<dyn SigningMethod> {
    jwt::get_signing_method(alg).unwrap_or_else(|| panic!("{alg} is registered"))
}

#[test]
fn validation_flags_are_the_go_bit_positions() {
    let flags = [
        jwt::VALIDATION_ERROR_MALFORMED,
        jwt::VALIDATION_ERROR_UNVERIFIABLE,
        jwt::VALIDATION_ERROR_SIGNATURE_INVALID,
        jwt::VALIDATION_ERROR_AUDIENCE,
        jwt::VALIDATION_ERROR_EXPIRED,
        jwt::VALIDATION_ERROR_ISSUED_AT,
        jwt::VALIDATION_ERROR_ISSUER,
        jwt::VALIDATION_ERROR_NOT_VALID_YET,
        jwt::VALIDATION_ERROR_ID,
        jwt::VALIDATION_ERROR_CLAIMS_INVALID,
    ];
    for (i, f) in flags.iter().enumerate() {
        assert_eq!(*f, 1 << i);
    }
}

#[test]
fn validation_error_accessors() {
    let mut err = jwt::new_validation_error("boom", jwt::VALIDATION_ERROR_EXPIRED | jwt::VALIDATION_ERROR_ISSUER);
    assert_eq!((err.error().as_str(), err.to_string().as_str()), ("boom", "boom"));
    assert!(err.is(jwt::VALIDATION_ERROR_EXPIRED) && err.is(jwt::VALIDATION_ERROR_ISSUER));
    assert!(!err.is(jwt::VALIDATION_ERROR_MALFORMED) && !err.valid());
    err.inner = Some(anyhow::anyhow!("inner wins"));
    assert_eq!(err.error(), "inner wins");
    let defaulted = jwt::ValidationError::default();
    assert!(defaulted.valid());
    assert_eq!(defaulted.error(), "token is invalid");
}

#[test]
fn hash_digest_sizes() {
    let table = [
        (crypto::SHA256, 32),
        (crypto::SHA384, 48),
        (crypto::SHA512, 64),
        (crypto::SHA3_256, 32),
        (crypto::SHA3_384, 48),
        (crypto::SHA3_512, 64),
    ];
    for (hash, size) in table {
        assert_eq!(hash.sum(b"abc").len(), size, "{hash:?}");
    }
}

#[test]
fn hash_sums_match_reference_vectors() {
    let hex_of = |hash: crypto::Hash| hex::encode(hash.sum(b"abc"));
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
    for alg in [
        "EdDSA", "ES256", "ES384", "ES512", "HS256", "HS384", "HS512", "RS256", "RS384", "RS512",
    ] {
        assert_eq!(method(alg).alg(), alg);
    }
    assert!(jwt::get_signing_method("nope").is_none());
    assert!(jwt::get_signing_method("none").is_none());
}

#[derive(Debug, Clone)]
struct Constant;

impl SigningMethod for Constant {
    fn verify(&self, signing: &str, signature: &str, _key: &dyn Any) -> anyhow::Result<()> {
        anyhow::ensure!(
            signature == format!("sig-of-{}", signing.len()),
            "bad constant signature"
        );
        Ok(())
    }
    fn sign(&self, signing: &str, _key: &dyn Any) -> anyhow::Result<String> {
        Ok(format!("sig-of-{}", signing.len()))
    }
    fn alg(&self) -> String {
        "X-CONSTANT".into()
    }
    fn clone_arc(&self) -> Arc<dyn SigningMethod> {
        Arc::new(self.clone())
    }
}

#[test]
fn custom_methods_can_be_registered_and_used_by_the_parser() {
    jwt::register_signing_method("X-CONSTANT", Box::new(|| Arc::new(Constant) as Arc<dyn SigningMethod>));
    assert_eq!(method("X-CONSTANT").alg(), "X-CONSTANT");
    let token = jwt::new(&*method("X-CONSTANT")).signed_string(Vec::<u8>::new()).unwrap();
    let (parsed, claims) = parse_text(&token, |_| Ok(Vec::<u8>::new())).unwrap();
    assert!(parsed.valid && claims.is_empty());
    assert_eq!(parsed.method.alg(), "X-CONSTANT");
    let forged = format!("{}.tampered", token.rsplit_once('.').unwrap().0);
    assert!(parse_text(&forged, |_| Ok(Vec::<u8>::new())).is_err());
}

#[test]
fn hmac_signatures_match_the_reference_for_every_key_spelling() {
    let key = b"hmac-test-key".to_vec();
    for alg in ["HS256", "HS384", "HS512"] {
        let signer = method(alg);
        let signing = "header.payload";
        let want = b64(&hs_sum(alg, &key, signing.as_bytes()));
        let keys: Vec<Box<dyn Any>> = vec![
            Box::new(key.clone()),
            Box::new(String::from_utf8(key.clone()).unwrap()),
            Box::new(key.clone().into_boxed_slice()),
            Box::new(&b"hmac-test-key"[..]),
        ];
        for k in &keys {
            assert_eq!(signer.sign(signing, k.as_ref()).unwrap(), want, "{alg}");
            signer.verify(signing, &want, k.as_ref()).unwrap();
        }
    }
}

#[test]
fn hmac_verify_rejects_bad_input() {
    let signer = method("HS256");
    let key = b"k".to_vec();
    let good = signer.sign("a.b", &key).unwrap();
    signer.verify("a.b", &good, &key).unwrap();
    assert_eq!(
        signer.verify("a.c", &good, &key).unwrap_err().to_string(),
        "signature is invalid"
    );
    assert!(signer.verify("a.b", &b64(b"short"), &key).is_err());
    assert!(signer.verify("a.b", "!!!", &key).is_err());
    assert_eq!(
        signer.verify("a.b", &good, &42u32).unwrap_err().to_string(),
        "key is of invalid type"
    );
    assert_eq!(signer.sign("a.b", &42u32).unwrap_err().to_string(), "key is of invalid type");
    let other = method("HS384").sign("a.b", &key).unwrap();
    assert!(signer.verify("a.b", &other, &key).is_err());
}

#[test]
fn hmac_with_an_unsupported_hash_is_unavailable() {
    let key = b"k".to_vec();
    for hash in [crypto::SHA3_256, crypto::SHA3_384, crypto::SHA3_512] {
        let signer = jwt::SigningMethodHMAC {
            name: "HSX".into(),
            hash: hash,
        };
        assert_eq!(
            signer.sign("a.b", &key).unwrap_err().to_string(),
            "the requested hash function is unavailable"
        );
        let signal = b64(b"anything");
        assert_eq!(
            signer.verify("a.b", &signal, &key).unwrap_err().to_string(),
            "the requested hash function is unavailable"
        );
        assert_eq!(signer.alg(), "HSX");
    }
}

#[test]
fn hmac_methods_clone_into_arcs() {
    let signer = jwt::SigningMethodHMAC { name: "HS512".into(), hash: crypto::SHA512 };
    let arc = SigningMethod::clone_arc(&signer);
    assert_eq!(arc.alg(), "HS512");
    assert_eq!(signer.alg(), "HS512");
    assert_eq!(SigningMethod::alg(&signer), "HS512");
}

#[test]
fn segments_are_unpadded_base64url() {
    assert_eq!(jwt::encode_segment(&[0xfb, 0xff, 0xfe]), "-__-");
    assert_eq!(jwt::encode_segment(b""), "");
    assert_eq!(jwt::decode_segment("-__-").unwrap(), vec![0xfb, 0xff, 0xfe]);
    assert_eq!(
        jwt::decode_segment("aGk=").unwrap(),
        b"hi",
        "trailing padding is tolerated"
    );
    assert_eq!(jwt::decode_segment("aGk").unwrap(), b"hi");
    assert!(jwt::decode_segment("a b").is_err());
    assert!(
        jwt::decode_segment("+/+/").is_err(),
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
    for key in boxed {
        assert_eq!(key.downcast_ref::<Vec<u8>>().unwrap(), &expect);
    }
    let passthrough: Box<dyn Any + Send + Sync> = Box::new(5u8);
    assert_eq!(passthrough.into_key().downcast_ref::<u8>(), Some(&5));
    assert!(crate::it_tests::keys::rsa_a().clone().into_key().is::<rsa::RsaPrivateKey>());
    assert!(rsa::RsaPublicKey::from(crate::it_tests::keys::rsa_a())
        .into_key()
        .is::<rsa::RsaPublicKey>());
}
