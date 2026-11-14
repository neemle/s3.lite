use super::*;

#[test]
fn a_lookup_thread_that_panicked_is_reported_as_an_error() {
    let panicked: std::thread::Result<Result<String>> = Err(Box::new("boom"));
    assert_eq!(joinLookup(panicked).unwrap_err().to_string(), "remote environment lookup panicked");
    assert_eq!(joinLookup(Ok(Ok("v".to_string()))).unwrap(), "v");
    assert_eq!(joinLookup(Ok(Err(anyhow!("fetch failed")))).unwrap_err().to_string(), "fetch failed");
}

#[test]
fn the_signed_token_has_three_url_safe_parts_and_a_stable_signature() {
    let t = signEnvToken("alice", "KEY", "pw");
    let parts: Vec<&str> = t.split('.').collect();
    assert_eq!(parts.len(), 3);
    assert!(parts.iter().all(|p| !p.is_empty() && !p.contains('=') && !p.contains('+') && !p.contains('/')));
    // HS512 produces 64 bytes = 86 base64url characters
    assert_eq!(parts[2].len(), 86);
    // a different password gives a different signature over the same header (the claims differ in exp only by time)
    assert_ne!(signEnvToken("alice", "KEY", "other").split('.').nth(2), parts.get(2).copied());
}

#[test]
fn userinfo_comes_from_the_url_when_the_text_form_does_not_match() {
    let u = url::Url::parse("http://bob:secret@example.com:8080/p").unwrap();
    assert_eq!(fetchHTTPConstituentParts(&u), ("bob".to_string(), "secret".to_string(), "http://example.com:8080/p".to_string()));
    let anon = url::Url::parse("http://example.com/p").unwrap();
    assert_eq!(fetchHTTPConstituentParts(&anon), (String::new(), String::new(), "http://example.com/p".to_string()));
    let only_user = url::Url::parse("http://bob@example.com/p").unwrap();
    assert_eq!(fetchHTTPConstituentParts(&only_user).0, "bob");
}
