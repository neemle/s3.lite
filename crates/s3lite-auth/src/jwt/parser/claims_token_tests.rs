use super::*;
use hmac::Mac;
use std::cell::RefCell;
use std::time::{SystemTime, UNIX_EPOCH};

const SECRET: &[u8] = b"test-secret";
const HS256_HEADER: &str = r#"{"alg":"HS256","typ":"JWT"}"#;

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64
}

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn hmac_of(hash: CryptoHash, key: &[u8], input: &[u8]) -> Vec<u8> {
    match hash {
        CryptoHash::SHA256 => {
            let mut mac = crate::mac::keyed_mac::<hmac::Hmac<sha2::Sha256>>(key);
            mac.update(input);
            mac.finalize().into_bytes().to_vec()
        }
        CryptoHash::SHA384 => {
            let mut mac = crate::mac::keyed_mac::<hmac::Hmac<sha2::Sha384>>(key);
            mac.update(input);
            mac.finalize().into_bytes().to_vec()
        }
        CryptoHash::SHA512 => {
            let mut mac = crate::mac::keyed_mac::<hmac::Hmac<sha2::Sha512>>(key);
            mac.update(input);
            mac.finalize().into_bytes().to_vec()
        }
    }
}

fn signed_with(hash: CryptoHash, header: &str, payload: &str, key: &[u8]) -> String {
    let input = format!("{}.{}", b64(header.as_bytes()), b64(payload.as_bytes()));
    format!("{}.{}", input, b64(&hmac_of(hash, key, input.as_bytes())))
}

fn signed(payload: &str) -> String {
    signed_with(CryptoHash::SHA256, HS256_HEADER, payload, SECRET)
}

fn validation(error: &anyhow::Error) -> &base_claims::ValidationError {
    error.downcast_ref::<base_claims::ValidationError>().expect("the parser reports a validation error")
}

#[test]
fn the_package_buffers_and_signers_are_ready_before_the_first_token() {
    init();
    init();
    let (first, second) = borrow_hasher_bufs();
    assert_eq!(first.len(), BASE64_BUFFER_SIZE);
    assert_eq!(second.len(), BASE64_BUFFER_SIZE);
    BASE64_BUF_POOL.put(first);
    BASE64_BUF_POOL.put(second);

    assert_eq!(HMAC_SIGNERS.iter().map(|signer| signer.name.as_str()).collect::<Vec<_>>(), vec!["HS256", "HS384", "HS512"]);
}

#[test]
fn a_fresh_claims_object_carries_nothing() {
    let standard = new_standard_claims();
    assert_eq!(standard.access_key, "");
    assert_eq!(standard.standard_claims.expires_at, 0);

    let map = new_map_claims();
    assert_eq!(map.access_key, "");
    assert!(map.map_claims.is_empty());
}

#[test]
fn a_standard_claims_token_needs_a_key_to_be_verified() {
    let token = signed(r#"{"accessKey":"minioadmin"}"#);
    let mut claims = StandardClaims::default();
    let error = parse_with_standard_claims(&token, &mut claims, None).unwrap_err();
    assert_eq!(validation(&error).text, "no key was provided.");
    assert_ne!(validation(&error).errors & base_claims::VALIDATION_ERROR_UNVERIFIABLE, 0);
}

#[test]
fn a_standard_claims_token_is_read_and_verified_with_the_key_that_signed_it() {
    let expiry = now() + 3_600;
    let payload = format!(r#"{{"accessKey":"minioadmin","exp":{expiry},"iat":{},"iss":"issuer","aud":"audience","sub":"minioadmin","nbf":{}}}"#, now() - 10, now() - 10);
    let token = signed(&payload);

    let mut claims = StandardClaims::default();
    parse_with_standard_claims(&token, &mut claims, Some(SECRET)).unwrap();
    assert_eq!(claims.access_key, "minioadmin");
    assert_eq!(claims.standard_claims.expires_at, expiry);
    assert_eq!(claims.standard_claims.issuer, "issuer");
    assert_eq!(claims.standard_claims.audience, "audience");
}

#[test]
fn a_standard_claims_token_signed_with_another_key_is_refused() {
    let token = signed(r#"{"accessKey":"minioadmin"}"#);
    let mut claims = StandardClaims::default();
    assert_eq!(parse_with_standard_claims(&token, &mut claims, Some(b"another-secret")).unwrap_err().to_string(), "signature is invalid");
}

#[test]
fn a_standard_claims_token_without_an_account_name_is_refused() {
    let token = signed(r#"{"iss":"issuer"}"#);
    let mut claims = StandardClaims::default();
    let error = parse_with_standard_claims(&token, &mut claims, Some(SECRET)).unwrap_err();
    assert_eq!(validation(&error).text, "accessKey/sub missing");
    assert_ne!(validation(&error).errors & base_claims::VALIDATION_ERROR_CLAIMS_INVALID, 0);

    let subject_only = signed(r#"{"sub":"minioadmin"}"#);
    let mut claims = StandardClaims::default();
    parse_with_standard_claims(&subject_only, &mut claims, Some(SECRET)).unwrap();
    assert_eq!(claims.standard_claims.subject, "minioadmin", "sub alone names the account");
}

#[test]
fn an_expired_standard_claims_token_is_refused_after_its_signature_passes() {
    let token = signed(&format!(r#"{{"accessKey":"minioadmin","exp":{}}}"#, now() - 60));
    let mut claims = StandardClaims::default();
    let error = parse_with_standard_claims(&token, &mut claims, Some(SECRET)).unwrap_err();
    assert_eq!(validation(&error).text, "Token is expired");
    assert_eq!(claims.access_key, "minioadmin", "the claims were read before the token was rejected");
}

#[test]
fn a_token_whose_algorithm_is_not_hmac_cannot_be_verified() {
    for header in [r#"{"alg":"RS256","typ":"JWT"}"#, r#"{"alg":"none","typ":"JWT"}"#] {
        let token = signed_with(CryptoHash::SHA256, header, r#"{"accessKey":"minioadmin"}"#, SECRET);
        let mut claims = StandardClaims::default();
        let error = parse_with_standard_claims(&token, &mut claims, Some(SECRET)).unwrap_err();
        let algorithm = header.split('"').nth(3).unwrap();
        assert_eq!(error.to_string(), format!("signing method ({algorithm}) is unavailable."));
        assert_ne!(validation(&error).errors & base_claims::VALIDATION_ERROR_UNVERIFIABLE, 0);
    }
}

#[test]
fn the_three_hmac_algorithms_each_verify_their_own_tokens() {
    for (signer, name) in HMAC_SIGNERS.iter().zip(["HS256", "HS384", "HS512"]) {
        let header = format!(r#"{{"alg":"{name}","typ":"JWT"}}"#);
        let token = signed_with(signer.hash, &header, r#"{"accessKey":"minioadmin"}"#, SECRET);
        let mut claims = StandardClaims::default();
        parse_with_standard_claims(&token, &mut claims, Some(SECRET)).unwrap();
        assert_eq!(claims.access_key, "minioadmin", "{name} is verified with its own hash");
    }
}

#[test]
fn something_that_is_not_three_segments_is_not_a_token() {
    for bad in ["", "a", "a.b", "a.b.c.d"] {
        let mut claims = StandardClaims::default();
        let error = parse_with_standard_claims(bad, &mut claims, Some(SECRET)).unwrap_err();
        assert_eq!(error.to_string(), "signature is invalid", "{bad:?} is not header.payload.signature");
    }
}

#[test]
fn a_payload_that_is_not_json_is_reported_as_a_malformed_token() {
    let token = signed("not-json");
    let mut claims = StandardClaims::default();
    let error = parse_with_standard_claims(&token, &mut claims, Some(SECRET)).unwrap_err();
    assert_ne!(validation(&error).errors & base_claims::VALIDATION_ERROR_MALFORMED, 0);

    let array = signed("[1,2]");
    let mut claims = StandardClaims::default();
    let error = parse_with_standard_claims(&array, &mut claims, Some(SECRET)).unwrap_err();
    assert_eq!(error.to_string(), "Value is not an object", "the reason for the malformed token is kept");
    assert_ne!(validation(&error).errors & base_claims::VALIDATION_ERROR_MALFORMED, 0);
}

#[test]
fn a_header_that_carries_no_algorithm_or_no_valid_base64_is_malformed() {
    let no_alg = format!("{}.{}.{}", b64(br#"{"typ":"JWT"}"#), b64(br#"{"accessKey":"minioadmin"}"#), b64(b"junk"));
    let mut claims = StandardClaims::default();
    let error = parse_with_standard_claims(&no_alg, &mut claims, Some(SECRET)).unwrap_err();
    assert_eq!(error.to_string(), "Key path not found");
    assert_ne!(validation(&error).errors & base_claims::VALIDATION_ERROR_MALFORMED, 0);

    let broken = format!("!!!!!!.{}.{}", b64(br#"{"accessKey":"minioadmin"}"#), b64(b"junk"));
    let mut claims = StandardClaims::default();
    assert!(parse_with_standard_claims(&broken, &mut claims, Some(SECRET)).is_err(), "a header that is not base64url cannot be read");
}

#[test]
fn a_signature_that_is_not_base64url_is_refused_by_both_parsers() {
    let body = format!("{}.{}.!!!!", b64(HS256_HEADER.as_bytes()), b64(br#"{"accessKey":"minioadmin"}"#));

    let mut claims = StandardClaims::default();
    let error = parse_with_standard_claims(&body, &mut claims, Some(SECRET)).unwrap_err();
    assert!(error.downcast_ref::<base_claims::ValidationError>().is_none(), "the signature segment is read after the claims, so its own base64 failure is what the caller hears: {error}");

    let key_func = |_claims: &MapClaims| -> Result<Vec<u8>> { Ok(SECRET.to_vec()) };
    let mut claims = new_map_claims();
    let error = parse_with_claims(&body, &mut claims, Some(&key_func)).unwrap_err();
    assert!(error.downcast_ref::<base_claims::ValidationError>().is_none(), "the map parser reads the signature segment at the same point of its work: {error}");
}

#[test]
fn a_payload_that_is_not_base64url_is_a_malformed_token_for_both_parsers() {
    let body = format!("{}.!!!.{}", b64(HS256_HEADER.as_bytes()), b64(b"junk"));

    let mut claims = StandardClaims::default();
    let error = parse_with_standard_claims(&body, &mut claims, Some(SECRET)).unwrap_err();
    assert_ne!(validation(&error).errors & base_claims::VALIDATION_ERROR_MALFORMED, 0, "the payload is read before the signature, so the token is malformed");

    let key_func = |_claims: &MapClaims| -> Result<Vec<u8>> { Ok(SECRET.to_vec()) };
    let mut claims = new_map_claims();
    let error = parse_with_claims(&body, &mut claims, Some(&key_func)).unwrap_err();
    assert_ne!(validation(&error).errors & base_claims::VALIDATION_ERROR_MALFORMED, 0, "the map parser never reaches the key function of a token whose payload cannot be read");
}

#[test]
fn a_map_claims_token_needs_a_key_function() {
    let token = signed(r#"{"accessKey":"minioadmin"}"#);
    let mut claims = new_map_claims();
    let error = parse_with_claims(&token, &mut claims, None).unwrap_err();
    assert_eq!(validation(&error).text, "no Keyfunc was provided.");
    assert_ne!(validation(&error).errors & base_claims::VALIDATION_ERROR_UNVERIFIABLE, 0);
}

#[test]
fn the_key_function_is_asked_with_the_access_key_the_token_carries() {
    let token = signed(&format!(r#"{{"accessKey":"minioadmin","exp":{}}}"#, now() + 3_600));
    let asked = RefCell::new(String::new());
    let key_fn = |claims: &MapClaims| -> Result<Vec<u8>> {
        asked.borrow_mut().push_str(&claims.access_key);
        Ok(SECRET.to_vec())
    };
    let mut claims = new_map_claims();
    parse_with_claims(&token, &mut claims, Some(&key_fn)).unwrap();
    assert_eq!(asked.into_inner(), "minioadmin", "the key lookup sees the claims it has to find a key for");
    assert_eq!(claims.lookup("exp"), (String::new(), false));
}

#[test]
fn a_key_function_that_fails_stops_the_verification() {
    let token = signed(r#"{"accessKey":"minioadmin"}"#);
    let key_fn = |_claims: &MapClaims| -> Result<Vec<u8>> { Err(anyhow!("no key for this account")) };
    let mut claims = new_map_claims();
    assert_eq!(parse_with_claims(&token, &mut claims, Some(&key_fn)).unwrap_err().to_string(), "no key for this account");
}

#[test]
fn the_access_key_of_a_map_token_falls_back_to_its_subject() {
    let mut claims = new_map_claims();
    parse_with_claims(&signed(r#"{"sub":"minioadmin"}"#), &mut claims, Some(&|_c: &MapClaims| -> Result<Vec<u8>> { Ok(SECRET.to_vec()) })).unwrap();
    assert_eq!(claims.access_key, "minioadmin", "sub is the older spelling of the account name");

    let mut mixed = new_map_claims();
    parse_with_claims(&signed(r#"{"accessKey":42,"sub":"minioadmin"}"#), &mut mixed, Some(&|_c: &MapClaims| -> Result<Vec<u8>> { Ok(SECRET.to_vec()) })).unwrap();
    assert_eq!(mixed.access_key, "minioadmin", "an accessKey that is not text is no account name, so sub is used");

    let mut nobody = new_map_claims();
    let error = parse_with_claims(&signed(r#"{"accessKey":42}"#), &mut nobody, Some(&|_c: &MapClaims| -> Result<Vec<u8>> { Ok(SECRET.to_vec()) })).unwrap_err();
    assert_eq!(validation(&error).text, "accessKey/sub missing");
    assert_eq!(nobody.access_key, "");
}

#[test]
fn an_expired_map_claims_token_is_refused_after_its_signature_passes() {
    let token = signed(&format!(r#"{{"accessKey":"minioadmin","exp":{}}}"#, now() - 60));
    let mut claims = new_map_claims();
    let error = parse_with_claims(&token, &mut claims, Some(&|_c: &MapClaims| -> Result<Vec<u8>> { Ok(SECRET.to_vec()) })).unwrap_err();
    assert_eq!(validation(&error).text, "Token is expired");
}

#[test]
fn a_map_token_signed_with_another_key_is_refused() {
    let token = signed(r#"{"accessKey":"minioadmin"}"#);
    let mut claims = new_map_claims();
    let error = parse_with_claims(&token, &mut claims, Some(&|_c: &MapClaims| -> Result<Vec<u8>> { Ok(b"another-secret".to_vec()) })).unwrap_err();
    assert_eq!(error.to_string(), "signature is invalid");
}

#[test]
fn base64url_without_padding_is_decoded_into_the_buffer_it_is_given() {
    let mut buffer = [0u8; 16];
    assert_eq!(base64_decode_bytes(b"aGVsbG8", &mut buffer).unwrap(), 5);
    assert_eq!(&buffer[..5], b"hello");
    assert_eq!(base64_decode_bytes(b"", &mut buffer).unwrap(), 0, "an empty segment decodes to nothing");

    let error = base64_decode_bytes(b"aGVsbG8", &mut [0u8; 2]).unwrap_err();
    assert_eq!(error.to_string(), "illegal base64 data at input byte 2", "a segment longer than its buffer does not fit");
    assert!(base64_decode_bytes(b"!!!!", &mut buffer).is_err(), "a segment that is not base64url cannot be decoded");
}

#[test]
fn the_three_segments_of_a_token_are_split_at_the_dots() {
    let token = b"header.payload.signature";
    assert_eq!(split_token(token).unwrap(), [&b"header"[..], &b"payload"[..], &b"signature"[..]]);
    let [signing_input, signature] = split_signature(token).unwrap();
    assert_eq!(signing_input, b"header.payload");
    assert_eq!(signature, b"signature");

    assert!(split_token(b"header.payload").is_err());
    assert!(split_signature(b"one").is_err());
}

#[test]
fn a_token_longer_than_the_pool_buffer_is_cut_to_its_size() {
    let mut token_buf = vec![0u8; BASE64_BUFFER_SIZE];
    let long = "a".repeat(BASE64_BUFFER_SIZE + 1_000);
    assert_eq!(truncated_token(&long, &mut token_buf).len(), BASE64_BUFFER_SIZE);
    assert_eq!(truncated_token("abc", &mut token_buf), b"abc");

    let padding = "x".repeat(BASE64_BUFFER_SIZE);
    let huge = signed(&format!(r#"{{"accessKey":"minioadmin","pad":"{padding}"}}"#));
    let mut claims = StandardClaims::default();
    assert!(parse_with_standard_claims(&huge, &mut claims, Some(SECRET)).is_err(), "a token that does not fit the pooled buffer is cut and then fails to verify");
}

#[test]
fn each_hmac_algorithm_verifies_only_its_own_signature() {
    for signer in HMAC_SIGNERS.iter() {
        let signal = hmac_of(signer.hash, SECRET, b"header.payload");
        assert!(verify_hmac(signer, SECRET, b"header.payload", &signal).is_ok(), "{}", signer.name);
        assert_eq!(verify_hmac(signer, b"other-secret", b"header.payload", &signal).unwrap_err().to_string(), "signature is invalid", "{}", signer.name);
        assert_eq!(verify_hmac(signer, SECRET, b"other.payload", &signal).unwrap_err().to_string(), "signature is invalid", "{}", signer.name);
        assert_eq!(verify_hmac(signer, SECRET, b"header.payload", &[]).unwrap_err().to_string(), "signature is invalid", "an empty signature never matches", );
    }
}

#[test]
fn only_the_three_hmac_algorithms_are_available() {
    for name in ["HS256", "HS384", "HS512"] {
        assert_eq!(find_signer(name.as_bytes()).unwrap().name, name);
    }
    let error = find_signer(b"HS999").err().unwrap();
    assert_eq!(error.to_string(), "signing method (HS999) is unavailable.");
    assert_eq!(find_signer(b"").err().unwrap().to_string(), "signing method () is unavailable.");
}

#[test]
fn the_header_and_payload_of_a_token_can_be_read_without_verifying_anything() {
    let token = signed(r#"{"accessKey":"minioadmin"}"#);
    let mut buffer = vec![0u8; 4_096];
    let (algorithm, payload) = decode_unverified_parts(token.as_bytes(), &mut buffer).unwrap();
    assert_eq!(algorithm, b"HS256");
    assert_eq!(std::str::from_utf8(payload).unwrap(), r#"{"accessKey":"minioadmin"}"#);

    let mut buffer = vec![0u8; 4_096];
    let error = decode_unverified_parts(b"!!!.!!!.!!!", &mut buffer).unwrap_err();
    assert_ne!(validation(&error).errors & base_claims::VALIDATION_ERROR_MALFORMED, 0, "a segment that is not base64url is a malformed token, not a bad signature");
}

#[test]
fn a_decoding_failure_keeps_its_reason_inside_a_malformed_token_error() {
    let error = malformed_token("unexpected character".to_string());
    let validation = validation(&error);
    assert_eq!(validation.inner.as_deref(), Some("unexpected character"));
    assert_eq!(validation.text, "");
    assert_ne!(validation.errors & base_claims::VALIDATION_ERROR_MALFORMED, 0);
    assert_eq!(error.to_string(), "unexpected character");
}

#[test]
fn a_claim_of_the_wrong_kind_is_refused_with_the_name_of_its_field() {
    assert_eq!(claim_string("aud", b"text", jsonparser::ValueType::String).unwrap(), "text");
    assert_eq!(claim_string("aud", b"1", jsonparser::ValueType::Number).unwrap_err().to_string(), "aud: Expected string");
    assert_eq!(claim_number("exp", b"1700000000", jsonparser::ValueType::Number).unwrap(), 1_700_000_000);
    assert_eq!(claim_number("exp", b"text", jsonparser::ValueType::String).unwrap_err().to_string(), "exp: Expected number");
    assert!(claim_number("exp", b"1.5", jsonparser::ValueType::Number).is_err(), "a number token that is not a whole number of seconds is refused");
    assert!(claim_string("aud", &[0xff], jsonparser::ValueType::String).is_err(), "text that is not UTF-8 is refused");
}