use super::*;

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
