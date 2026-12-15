use super::*;

#[test]
fn a_map_token_signed_with_another_key_is_refused() {
    let token = signed(r#"{"accessKey":"s3literoot"}"#);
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
    let huge = signed(&format!(r#"{{"accessKey":"s3literoot","pad":"{padding}"}}"#));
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
    let token = signed(r#"{"accessKey":"s3literoot"}"#);
    let mut buffer = vec![0u8; 4_096];
    let (algorithm, payload) = decode_unverified_parts(token.as_bytes(), &mut buffer).unwrap();
    assert_eq!(algorithm, b"HS256");
    assert_eq!(std::str::from_utf8(payload).unwrap(), r#"{"accessKey":"s3literoot"}"#);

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
