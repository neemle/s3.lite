use super::NATSArgs;

// A client certificate is only usable as a pair. Both TLS modes of the target keep an incomplete one out of the
// client: the plain path never hands the SDK a half path, and the unverified path never reads a key pair for one.
fn tls(cert: &str, key: &str, skip_verify: bool) -> NATSArgs {
    NATSArgs { tls: true, tls_skip_verify: skip_verify, client_cert: cert.into(), client_key: key.into(), ..Default::default() }
}

#[test]
fn nats_gives_the_client_a_certificate_only_when_both_halves_are_configured() {
    let options = format!("{:?}", tls("/fixtures/client.crt", "/fixtures/client.key", false).connect_options().unwrap());
    assert!(options.contains(r#""client_cert": Some("/fixtures/client.crt")"#), "a complete pair reaches the client: {options}");
    assert!(options.contains(r#""client_key": Some("/fixtures/client.key")"#), "a complete pair reaches the client: {options}");

    for half in [tls("/fixtures/client.crt", "", false), tls("", "/fixtures/client.key", false)] {
        let options = format!("{:?}", half.connect_options().unwrap());
        assert!(options.contains(r#""client_cert": None"#) && options.contains(r#""client_key": None"#), "half a certificate is not handed over: {options}");
    }
}

#[test]
fn nats_reads_a_client_identity_only_when_both_halves_are_configured() {
    // With server verification disabled the key pair is read here, so a complete pair reports the missing file and a half pair is never read.
    let failure = tls("/nonexistent/client.crt", "/nonexistent/client.key", true).connect_options().err().unwrap();
    assert!(failure.to_string().contains("Unable to read the public key"), "a complete pair is loaded: {failure}");

    for half in [tls("/nonexistent/client.crt", "", true), tls("", "/nonexistent/client.key", true)] {
        assert!(half.connect_options().is_ok(), "half a certificate is never read");
    }
}

// The login of the event connection is a pair as well: the target sends it only when both halves are configured,
// which is what the integration suite checks on the CONNECT frame. Here the decision itself is the subject.
fn login(username: &str, password: &str) -> Option<(String, String)> {
    NATSArgs { username: username.into(), password: password.into(), ..Default::default() }.event_login()
}

#[test]
fn nats_uses_a_login_only_when_both_halves_are_configured() {
    assert_eq!(login("events", "secret"), Some(("events".to_string(), "secret".to_string())));

    for half in [login("events", ""), login("", "secret"), login("", "")] {
        assert_eq!(half, None, "half a login is not used");
    }
}
