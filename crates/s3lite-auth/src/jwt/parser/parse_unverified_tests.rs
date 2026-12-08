use super::*;
use base64::Engine;

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn token(header: &str, payload: &str) -> String {
    format!("{}.{}.{}", b64(header.as_bytes()), b64(payload.as_bytes()), b64(b"not-checked"))
}

#[test]
fn a_token_can_be_read_without_checking_its_signature() {
    let signed = token(r#"{"alg":"HS512","typ":"JWT"}"#, r#"{"accessKey":"minioadmin","exp":1700000000}"#);
    let mut claims = MapClaims::default();
    let mut buffer = vec![0u8; 4_096];
    let signer = parse_unverified_map_claims(signed.as_bytes(), &mut claims, &mut buffer).unwrap();
    assert_eq!(signer.name, "HS512", "the parser still names the algorithm the token asks for");
    assert_eq!(claims.map_claims["accessKey"], serde_json::Value::from("minioadmin"));
    assert_eq!(claims.access_key, "", "nothing is resolved here, the signature is not even looked at");
}

#[test]
fn a_token_that_asks_for_an_algorithm_this_parser_does_not_run_is_refused() {
    let signed = token(r#"{"alg":"ES256","typ":"JWT"}"#, r#"{"accessKey":"minioadmin"}"#);
    let mut claims = MapClaims::default();
    let mut buffer = vec![0u8; 4_096];
    let error = parse_unverified_map_claims(signed.as_bytes(), &mut claims, &mut buffer).err().unwrap();
    assert_eq!(error.to_string(), "signing method (ES256) is unavailable.");
}

#[test]
fn a_payload_that_is_not_a_json_object_is_a_malformed_token() {
    let mut buffer = vec![0u8; 4_096];

    let mut claims = MapClaims::default();
    let error = parse_unverified_map_claims(token(r#"{"alg":"HS256"}"#, "not-json").as_bytes(), &mut claims, &mut buffer).err().unwrap();
    let validation = error.downcast_ref::<base_claims::ValidationError>().unwrap();
    assert_ne!(validation.errors & base_claims::VALIDATION_ERROR_MALFORMED, 0);

    let mut claims = MapClaims::default();
    assert!(parse_unverified_map_claims(token(r#"{"alg":"HS256"}"#, "[1,2]").as_bytes(), &mut claims, &mut buffer).is_err(), "an array is not a set of claims");

    assert!(parse_unverified_map_claims(b"a.b", &mut claims, &mut buffer).is_err(), "a token needs all three segments");
}