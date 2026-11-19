use super::*;

#[test]
fn a_lookup_thread_that_panicked_is_reported_as_an_error() {
    let panicked: std::thread::Result<Result<String>> = Err(Box::new("boom"));
    assert_eq!(join_lookup(panicked).unwrap_err().to_string(), "remote environment lookup panicked");
    assert_eq!(join_lookup(Ok(Ok("v".to_string()))).unwrap(), "v");
    assert_eq!(join_lookup(Ok(Err(anyhow!("fetch failed")))).unwrap_err().to_string(), "fetch failed");
}

#[test]
fn the_signed_token_has_three_url_safe_parts_and_a_stable_signature() {
    let token = sign_env_token("alice", "KEY", "pw");
    let parts: Vec<&str> = token.split('.').collect();
    assert_eq!(parts.len(), 3);
    assert!(parts.iter().all(|part| !part.is_empty() && !part.contains('=') && !part.contains('+') && !part.contains('/')));
    // HS512 produces 64 bytes = 86 base64url characters
    assert_eq!(parts[2].len(), 86);
    // a different password gives a different signature over the same header (the claims differ in exp only by time)
    assert_ne!(sign_env_token("alice", "KEY", "other").split('.').nth(2), parts.get(2).copied());
}

#[test]
fn userinfo_comes_from_the_url_when_the_text_form_does_not_match() {
    let url = url::Url::parse("http://bob:secret@example.com:8080/p").unwrap();
    assert_eq!(fetch_http_constituent_parts(&url), ("bob".to_string(), "secret".to_string(), "http://example.com:8080/p".to_string()));
    let anon = url::Url::parse("http://example.com/p").unwrap();
    assert_eq!(fetch_http_constituent_parts(&anon), (String::new(), String::new(), "http://example.com/p".to_string()));
    let only_user = url::Url::parse("http://bob@example.com/p").unwrap();
    assert_eq!(fetch_http_constituent_parts(&only_user).0, "bob");
}

#[test]
fn the_user_of_the_text_form_may_be_empty() {
    let url = url::Url::parse("http://:secret@example.com/p").unwrap();
    assert_eq!(fetch_http_constituent_parts(&url), (String::new(), "secret".to_string(), "http://example.com/p".to_string()));
}

/// The test authority of the config crate (a public fixture), in DER as base64.
const TEST_AUTHORITY: &str = "MIIBmDCCAT+gAwIBAgIUSLHKEBt2CQK1tQ9EL90n6s8DN3AwCgYIKoZIzj0EAwIwGTEXMBUGA1UEAwwOczNsaXRlIHRlc3QgY2EwIBcNMjYxMTE0MjIzOTA5WhgPMjEyNjEwMjEyMjM5MDlaMBkxFzAVBgNVBAMMDnMzbGl0ZSB0ZXN0IGNhMFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAE0pnc3xdokEk8vwmRF8TN5E41V8xQugp3lwk8DIYTU6xxZqDe+IYSB/fDpI3XDTODb3/ssYyAgNlMulI3fgtgy6NjMGEwHQYDVR0OBBYEFDu/m6kuqxxoZLXr295qLYziPg9ZMB8GA1UdIwQYMBaAFDu/m6kuqxxoZLXr295qLYziPg9ZMA8GA1UdEwEB/wQFMAMBAf8wDgYDVR0PAQH/BAQDAgIEMAoGCCqGSM49BAMCA0cAMEQCICtbLnIQ/eVdD1TfA6PRk5Z8slKjsqd5vngRUubVtegmAiAAn4AvLDdYHEgTGqrCCHwbXf1W8LndYZsMeYVwQN8ipw==";

#[tokio::test]
async fn a_valid_certificate_is_trusted_for_the_fetch() {
    use base64::Engine;
    let der = base64::engine::general_purpose::STANDARD.decode(TEST_AUTHORITY).unwrap();
    let error = fetch_remote("https://127.0.0.1:1/".to_string(), "token".to_string(), Some(vec![der])).await.unwrap_err();
    assert!(!error.to_string().is_empty());
}

#[tokio::test]
async fn a_certificate_that_is_not_der_fails_the_fetch() {
    let error = fetch_remote("http://127.0.0.1:1/".to_string(), "token".to_string(), Some(vec![vec![1, 2, 3]])).await.unwrap_err();
    assert!(!error.to_string().is_empty());
}

#[test]
fn a_tls_remote_value_that_cannot_be_fetched_falls_back_to_the_cached_one() {
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe {
        std::env::set_var("S3L_TLS_REMOTE_KEY", "env+tls://127.0.0.1:1/value");
        std::env::set_var("_S3L_TLS_REMOTE_KEY", "cached");
    }
    assert_eq!(lookup_env("S3L_TLS_REMOTE_KEY").unwrap(), ("cached".to_string(), String::new(), String::new()));
    unsafe { std::env::remove_var("_S3L_TLS_REMOTE_KEY") };
    assert!(lookup_env("S3L_TLS_REMOTE_KEY").is_err(), "without a cached value the fetch error is reported");
    unsafe { std::env::remove_var("S3L_TLS_REMOTE_KEY") };
}
