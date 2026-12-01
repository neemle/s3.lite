use super::*;
use serde_json::json;
use crate::jwt_v4::MapClaims;
use crate::jwt_v4::{VALIDATION_ERROR_EXPIRED, VALIDATION_ERROR_ISSUER};

fn hmac_method(alg: &str) -> Arc<dyn SigningMethod> {
    get_signing_method(alg).unwrap_or_else(|| panic!("{alg} is registered by default"))
}

struct BrokenClaims;

impl Claims for BrokenClaims {
    fn valid(&self) -> Result<()> {
        Err(anyhow::anyhow!("the claims are broken"))
    }
    fn to_json(&self) -> Result<Vec<u8>> {
        Err(anyhow::anyhow!("this claims object cannot be encoded"))
    }
    fn from_json(&mut self, _data: &[u8]) -> Result<()> {
        Ok(())
    }
}

struct EmptyClaims;

impl Claims for EmptyClaims {
    fn valid(&self) -> Result<()> {
        Ok(())
    }
    fn to_json(&self) -> Result<Vec<u8>> {
        Ok(b"{\"sub\":\"qwen\"}".to_vec())
    }
    fn from_json(&mut self, _data: &[u8]) -> Result<()> {
        Ok(())
    }
}

#[test]
fn a_validation_error_is_built_from_its_text_and_flags() {
    let built = new_validation_error("Token is expired", VALIDATION_ERROR_CLAIMS_INVALID | VALIDATION_ERROR_EXPIRED);
    assert_eq!(built.error(), "Token is expired");
    assert!(built.is(VALIDATION_ERROR_EXPIRED));
    assert!(built.is(VALIDATION_ERROR_CLAIMS_INVALID));
    assert!(!built.is(VALIDATION_ERROR_ISSUER));

    let wrapped = v_err("signing method (alg) is unspecified.", VALIDATION_ERROR_UNVERIFIABLE);
    let inner = wrapped.downcast_ref::<ValidationError>().expect("v_err carries a ValidationError");
    assert_eq!(inner.text, "signing method (alg) is unspecified.");
    assert!(inner.is(VALIDATION_ERROR_UNVERIFIABLE));
    assert_eq!(wrapped.to_string(), "signing method (alg) is unspecified.");
}

#[test]
fn every_spelling_of_an_hmac_secret_is_accepted() {
    assert_eq!(hmac_key(&b"secret".to_vec()).expect("a vector is a key"), b"secret");
    assert_eq!(hmac_key(&String::from("secret")).expect("a string is a key"), b"secret");
    let boxed: Box<[u8]> = b"secret".to_vec().into_boxed_slice();
    assert_eq!(hmac_key(&boxed).expect("a boxed slice is a key"), b"secret");
    let static_slice: &'static [u8] = b"secret";
    assert_eq!(hmac_key(&static_slice).expect("a static slice is a key"), b"secret");
    assert!(hmac_key(&42u32).is_none(), "anything else has no key bytes");
}

#[test]
fn the_hmac_of_a_message_matches_the_reference_digests() {
    let message = b"The quick brown fox jumps over the lazy dog";
    assert_eq!(
        hex::encode(hmac_sum(crypto::SHA256, b"key", message).expect("SHA256 is available")),
        "f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8"
    );
    assert_eq!(
        hex::encode(hmac_sum(crypto::SHA384, b"key", message).expect("SHA384 is available")),
        "d7f4727e2c0b39ae0f1e40cc96f60242d5b7801841cea6fc592c5d3e1ae50700582a96cf35e1e554995fe4e03381c237"
    );
    assert_eq!(
        hex::encode(hmac_sum(crypto::SHA512, b"key", message).expect("SHA512 is available")),
        "b42af09057bac1e2d41708e48a902e09b5ff7f12ab428a4fe86653c73dd248fb82f948a549f7b791a5b41915ee4d1ec3935357e4e2317250d0372afa2ebeeb3a"
    );
    assert_ne!(
        hmac_sum(crypto::SHA256, b"other", message).unwrap(),
        hmac_sum(crypto::SHA256, b"key", message).unwrap(),
        "the key changes the mac"
    );
}

#[test]
fn a_hash_without_an_hmac_implementation_is_reported_as_unavailable() {
    let error = hmac_sum(crypto::SHA3_256, b"key", b"message").expect_err("SHA3 has no HMAC here");
    assert_eq!(error.to_string(), "the requested hash function is unavailable");
}

#[test]
fn a_digest_shorter_than_half_the_field_size_is_refused() {
    let p256 = EcdsaPrivateKey::P256(p256::ecdsa::SigningKey::from_bytes(&[7u8; 32].into()).expect("a fixed scalar is a P-256 key"));
    let p384 = EcdsaPrivateKey::P384(p384::ecdsa::SigningKey::from_bytes(&[1u8; 48].into()).expect("a fixed scalar is a P-384 key"));
    let p521 = EcdsaPrivateKey::P521(p521::ecdsa::SigningKey::from_bytes(&[1u8; 66].into()).expect("a fixed scalar is a P-521 key"));

    refuse_short_digest(&p256, &vec![9u8; 16]).expect("16 bytes is exactly half the P-256 field");
    let short = refuse_short_digest(&p256, &vec![9u8; 15]).expect_err("15 bytes is below half the P-256 field");
    assert_eq!(short.to_string(), "ecdsa: the 15 byte digest is shorter than half the field size");

    refuse_short_digest(&p384, &vec![9u8; 24]).expect("24 bytes is exactly half the P-384 field");
    let short = refuse_short_digest(&p384, &vec![9u8; 23]).expect_err("23 bytes is below half the P-384 field");
    assert_eq!(short.to_string(), "ecdsa: the 23 byte digest is shorter than half the field size");

    refuse_short_digest(&p521, &vec![9u8; 33]).expect("33 bytes is exactly half the P-521 field");
    let short = refuse_short_digest(&p521, &vec![9u8; 32]).expect_err("32 bytes is below half the P-521 field");
    assert_eq!(short.to_string(), "ecdsa: the 32 byte digest is shorter than half the field size");
}

#[test]
fn every_hash_bring_its_own_digest_info_to_pkcs1_v15() {
    for (hash, digest_len, prefix) in [
        (crypto::SHA256, 32, DIGEST_INFO_SHA256.as_slice()),
        (crypto::SHA384, 48, DIGEST_INFO_SHA384.as_slice()),
        (crypto::SHA512, 64, DIGEST_INFO_SHA512.as_slice()),
        (crypto::SHA3_256, 32, DIGEST_INFO_SHA3_256.as_slice()),
        (crypto::SHA3_384, 48, DIGEST_INFO_SHA3_384.as_slice()),
        (crypto::SHA3_512, 64, DIGEST_INFO_SHA3_512.as_slice()),
    ] {
        let scheme = pkcs1v15_scheme(hash);
        assert_eq!(scheme.hash_len, Some(digest_len), "{hash:?} announces its digest length");
        assert_eq!(&*scheme.prefix, prefix, "{hash:?} carries its DigestInfo prefix");
    }
    assert_ne!(pkcs1v15_scheme(crypto::SHA256).prefix, pkcs1v15_scheme(crypto::SHA384).prefix);
}

#[test]
fn leading_zeros_are_stripped_without_losing_a_non_zero_byte() {
    assert_eq!(strip_leading_zeros(&[0, 0, 1, 2]), &[1, 2][..]);
    assert_eq!(strip_leading_zeros(&[1, 2]), &[1, 2][..]);
    assert_eq!(strip_leading_zeros(&[0, 0]), Vec::<u8>::new(), "an all zero integer becomes empty");
    assert_eq!(strip_leading_zeros(&[]), Vec::<u8>::new());
}

#[test]
fn r_and_s_are_padded_to_the_field_size_and_refused_when_they_do_not_fit() {
    assert_eq!(padded_rs(&[1, 2], &[3], 2).expect("both fit"), vec![1, 2, 0, 3]);
    assert_eq!(padded_rs(&[0, 0, 1], &[0, 2], 1).expect("zeros do not count"), vec![1, 2]);
    assert_eq!(padded_rs(&[], &[], 2).expect("zero is a legal integer"), vec![0, 0, 0, 0]);
    assert!(padded_rs(&[1, 2, 3], &[3], 2).is_none(), "r is longer than the field");
    assert!(padded_rs(&[1], &[2, 3, 4], 2).is_none(), "s is longer than the field");
    assert_eq!(padded_rs(&[1, 2], &[3, 4], 2).expect("exactly the field size fits"), vec![1, 2, 3, 4]);
}

#[test]
fn a_segment_is_base64url_with_the_padding_stripped() {
    assert_eq!(encode_segment(b"hello"), "aGVsbG8");
    assert_eq!(decode_segment("aGVsbG8").expect("no padding needed"), b"hello");
    assert_eq!(decode_segment("aGVsbG8=").expect("padding is tolerated").as_slice(), b"hello");
    assert_eq!(decode_segment("").expect("the empty segment decodes"), Vec::<u8>::new());
    let error = decode_segment("!!!").expect_err("not base64url");
    assert!(error.downcast_ref::<base64::DecodeError>().is_some(), "the decoder says why: {error}");
    let bytes = [0u8, 255, 128, 64];
    assert_eq!(decode_segment(&encode_segment(&bytes)).expect("round trip"), bytes);
}

#[test]
fn a_time_claim_may_be_a_number_or_a_string_of_a_number() {
    assert_eq!(number_of(&Value::from(1_700_000_000i64)), Some(1_700_000_000f64));
    assert_eq!(number_of(&Value::from("1700000000")), Some(1_700_000_000f64));
    assert_eq!(number_of(&Value::from("not a number")), None);
    assert_eq!(number_of(&Value::Bool(true)), None, "a boolean is not a time");
    assert_eq!(number_of(&Value::Null), None);
}

#[test]
fn the_unix_time_of_a_claim_comes_from_the_time_crate() {
    let now = now_unix();
    let direct = s3lite_time::Timestamp::now().timestamp();
    assert!((now - direct).abs() <= 2, "now_unix is the same clock as Timestamp::now ({now} vs {direct})");
}

#[test]
fn a_new_token_describes_itself_in_its_header() {
    let token = new(hmac_method("HS256").as_ref());
    assert_eq!(token.header["alg"], Value::String("HS256".to_string()));
    assert_eq!(token.header["typ"], Value::String("JWT".to_string()));
    assert_eq!(token.claims, json!({}));
    assert_eq!(token.claims_json, b"{}");
    assert_eq!(token.raw, "");
    assert_eq!(token.signature, "");
    assert!(!token.valid);
    assert_eq!(token.method.alg(), "HS256");
    assert_eq!(token.signing_string(), "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.e30");
}

#[test]
fn claims_that_cannot_be_encoded_become_an_empty_object() {
    let token = new_with_claims(hmac_method("HS512").as_ref(), &BrokenClaims);
    assert_eq!(token.claims_json, b"{}");
    assert_eq!(token.method.alg(), "HS512");
}

#[test]
fn the_claims_of_a_new_token_keep_their_json() {
    let token = new_with_claims(hmac_method("HS256").as_ref(), &EmptyClaims);
    assert_eq!(token.claims_json, b"{\"sub\":\"qwen\"}");
    assert_eq!(token.claims, json!({"sub": "qwen"}));

    let mut claims = MapClaims::new();
    claims.insert("exp".to_string(), Value::from(1_800_000_000i64));
    let token = new_with_claims(hmac_method("HS384").as_ref(), &claims);
    assert_eq!(serde_json::from_slice::<Value>(&token.claims_json).expect("the claims are json"), json!({"exp": 1_800_000_000i64}));

    let empty = new_with_claims_json(hmac_method("HS256").as_ref(), Vec::new());
    assert_eq!(empty.claims, Value::Null, "claims that are not json at all become null");
    assert_eq!(empty.claims_json, Vec::<u8>::new());
}

#[test]
fn the_signature_of_a_token_is_checked_over_the_first_two_segments() {
    let token = new(hmac_method("HS256").as_ref());
    let signed = token.signed_string(b"secret".as_slice()).expect("HS256 signs with a byte key");
    let parts: Vec<String> = signed.split('.').map(str::to_string).collect();
    let mut checked = token.clone();
    checked.signature = parts[2].clone();

    assert!(signature_error(&checked, &parts, &b"secret".to_vec()).is_none(), "the right key verifies");
    let wrong = signature_error(&checked, &parts, &b"other".to_vec()).expect("another key does not verify");
    assert_eq!(wrong.to_string(), "signature is invalid");
    let no_key = signature_error(&checked, &parts, &42u32).expect("a number is not an hmac key");
    assert_eq!(no_key.to_string(), "key is of invalid type");
}

#[test]
fn a_decoding_failure_becomes_a_malformed_validation_error() {
    let wrapped = malformed(anyhow::anyhow!("unexpected end of input"));
    let inner = wrapped.downcast_ref::<ValidationError>().expect("malformed wraps a ValidationError");
    assert!(inner.is(VALIDATION_ERROR_MALFORMED));
    assert_eq!(inner.text, "", "the message comes from the cause");
    assert_eq!(wrapped.to_string(), "unexpected end of input");
}

#[test]
fn the_header_segment_is_decoded_or_explained() {
    let header = r#"{"alg":"HS256","typ":"JWT"}"#;
    let parsed = parse_header_segment("x.y.z", &encode_segment(header.as_bytes())).expect("a real header parses");
    assert_eq!(parsed["alg"], Value::String("HS256".to_string()));

    let bearer = parse_header_segment("Bearer x.y.z", "!!!").expect_err("a token string with a bearer prefix says so");
    let bearer_error = bearer.downcast_ref::<ValidationError>().expect("the bearer message is a validation error");
    assert_eq!(bearer_error.text, "tokenstring should not contain 'bearer '");
    assert!(bearer_error.is(VALIDATION_ERROR_MALFORMED));

    let broken = parse_header_segment("x.y.z", "!!!").expect_err("a broken segment is malformed");
    assert!(broken.downcast_ref::<ValidationError>().expect("malformed").is(VALIDATION_ERROR_MALFORMED));

    let not_json = parse_header_segment("x.y.z", &encode_segment(b"not json")).expect_err("a header that is not json is malformed");
    assert!(not_json.downcast_ref::<ValidationError>().expect("malformed").is(VALIDATION_ERROR_MALFORMED));
}

#[test]
fn the_alg_member_of_the_header_selects_the_signing_method() {
    let mut header = Map::new();
    header.insert("alg".to_string(), Value::String("HS384".to_string()));
    assert_eq!(signing_method_of(&header).expect("HS384 is registered").alg(), "HS384");

    header.insert("alg".to_string(), Value::String("XX999".to_string()));
    let unavailable = signing_method_of(&header).err().expect("an unknown alg is not usable");
    let unavailable = unavailable.downcast_ref::<ValidationError>().expect("unavailable is a validation error");
    assert_eq!(unavailable.text, "signing method (alg) is unavailable.");
    assert!(unavailable.is(VALIDATION_ERROR_UNVERIFIABLE));

    header.insert("alg".to_string(), Value::from(256));
    let unspecified = signing_method_of(&header).err().expect("an alg that is not a string names nothing");
    assert_eq!(unspecified.downcast_ref::<ValidationError>().expect("unspecified").text, "signing method (alg) is unspecified.");

    header.remove("alg");
    assert_eq!(signing_method_of(&header).err().expect("no alg at all").to_string(), "signing method (alg) is unspecified.");
}

// One key function answers every question of this test: the header's "kid" says whether the
// keystore has the key, does not have it, or is not answering at all.
fn keystore_answer(token: &crate::jwt_v4::Token) -> crate::prelude::Result<Vec<u8>> {
    match token.header.get("kid").and_then(Value::as_str) {
        Some("mine") => Ok(b"secret".to_vec()),
        Some("gone") => Err(anyhow::anyhow!("the store is down")),
        _ => Err(v_err("no key for you", VALIDATION_ERROR_ISSUER)),
    }
}

#[test]
fn a_key_function_that_fails_becomes_an_unverifiable_token_error() {
    let mut token = new(hmac_method("HS256").as_ref());

    let ask = keystore_answer as fn(&crate::jwt_v4::Token) -> crate::prelude::Result<Vec<u8>>;
    token.header.insert("kid".to_string(), Value::String("mine".to_string()));
    let key = lookup_key(&token, ask).expect("a working key function hands over its key");
    assert_eq!(key, b"secret");

    token.header.insert("kid".to_string(), Value::String("absent".to_string()));
    let own = lookup_key(&token, ask).expect_err("the error of the key function itself is kept");
    let own = own.downcast_ref::<ValidationError>().expect("the key function error stays a validation error");
    assert_eq!(own.text, "no key for you");
    assert!(own.is(VALIDATION_ERROR_ISSUER));

    token.header.insert("kid".to_string(), Value::String("gone".to_string()));
    let other = lookup_key(&token, ask).expect_err("any other error makes the token unverifiable");
    let other = other.downcast_ref::<ValidationError>().expect("wrapped as a validation error");
    assert!(other.is(VALIDATION_ERROR_UNVERIFIABLE));
    assert_eq!(other.text, "");
    assert_eq!(other.error(), "the store is down");
}

#[test]
fn the_claims_write_their_own_validation_error() {
    let mut claims = MapClaims::new();
    claims.insert("exp".to_string(), Value::from(now_unix() + 3_600));
    let ok = validate_claims(&claims);
    assert!(ok.valid());
    assert_eq!(ok.error(), "token is invalid", "a valid claims object has nothing to report");

    claims.insert("exp".to_string(), Value::from(now_unix() - 3_600));
    let expired = validate_claims(&claims);
    assert_eq!(expired.text, "Token is expired");
    assert!(expired.is(VALIDATION_ERROR_EXPIRED));
    assert!(expired.inner.is_none(), "the claims error is a validation error, not a foreign cause");

    let broken = validate_claims(&BrokenClaims);
    assert!(broken.is(VALIDATION_ERROR_CLAIMS_INVALID));
    assert_eq!(broken.error(), "the claims are broken");
    assert_eq!(broken.text, "");
}

#[test]
fn a_registered_signing_method_is_found_by_its_alg_name() {
    struct OnlyHs256;
    impl SigningMethod for OnlyHs256 {
        fn verify(&self, _signing_string: &str, _signature: &str, _key: &dyn Any) -> Result<()> {
            Ok(())
        }
        fn sign(&self, _signing_string: &str, _key: &dyn Any) -> Result<String> {
            Ok("signed".to_string())
        }
        fn alg(&self) -> String {
            "QWEN-TEST".to_string()
        }
        fn clone_arc(&self) -> Arc<dyn SigningMethod> {
            Arc::new(Self)
        }
    }

    assert!(get_signing_method("QWEN-TEST").is_none(), "the alg is unknown before it is registered");
    register_signing_method("QWEN-TEST", Box::new(|| Arc::new(OnlyHs256) as Arc<dyn SigningMethod>));
    let found = get_signing_method("QWEN-TEST").expect("registering makes it findable");
    assert_eq!(found.alg(), "QWEN-TEST");
    assert!(get_signing_method("no-such-alg").is_none());
}