use super::*;

#[test]
fn direct_plain_ldap_uses_port_389_or_the_explicit_ipv6_port() {
    fn bind_peer() -> Socket {
        Socket::in_memory(CapturedStream::new(bind_response(1, true), Arc::default()))
    }

    let addresses: [(&str, SocketConnector); 2] = [
        ("localhost", |host, port, timeout| {
            assert_eq!((host, port, timeout), ("localhost", 389, None));
            Ok(bind_peer())
        }),
        ("[::1]:1389", |host, port, timeout| {
            assert_eq!((host, port, timeout), ("::1", 1389, None));
            Ok(bind_peer())
        }),
    ];
    for (address, connect) in addresses {
        let mut connection = dial_direct_with("tcp", address, None, connect).unwrap();

        connection.bind("cn=admin", "secret").unwrap();
    }
}

#[test]
fn direct_ldaps_uses_port_636_and_authenticates_the_directory() {
    let connect: SocketConnector = |host, port, timeout| {
        assert_eq!((host, port, timeout), ("localhost", 636, None));
        Ok(TlsPeer::socket(false))
    };
    let mut connection = dial_direct_with("tcp", "localhost", Some(tls::client_config()), connect).unwrap();

    assert!(matches!(connection.stream, Some(ConnStream::Tls(_))));
    connection.bind("cn=admin", "secret").unwrap();

    let empty = tls_config_with_roots(rustls::RootCertStore::empty());
    let error = dial_direct_with("tcp", "localhost", Some(empty), connect).unwrap_err();
    assert!(is_error_with_code(&error, ERROR_NETWORK));
    assert!(error.to_string().contains("TLS handshake failed"));
}

#[test]
fn ldap_dial_methods_preserve_the_connector_failure() {
    let failure: SocketConnector = |_, _, _| {
        Err(super::super::new_error(LDAP_RESULT_CONNECT_ERROR, "connection refused"))
    };
    let errors = [
        dial_direct_with("tcp", "directory.example", None, failure).unwrap_err(),
        dial_opts_with("ldap://directory.example", &[], failure, tls::client_config).unwrap_err(),
    ];

    for error in errors {
        assert!(is_error_with_code(&error, LDAP_RESULT_CONNECT_ERROR));
        assert_eq!(get_ldap_error(&error).unwrap().unwrap(), Some("connection refused"));
    }

    for error in [
        dial_opts_with("ldapi:///var/run/ldapi", &[], failure, tls::client_config).unwrap_err(),
        dial_direct_with("udp", "directory.example:389", None, failure).unwrap_err(),
        dial_direct_with("tcp", "directory.example:ldap", None, failure).unwrap_err(),
    ] {
        assert!(is_error_with_code(&error, ERROR_NETWORK));
    }
}

#[test]
fn ldaps_rejects_a_scoped_ipv6_address_as_a_certificate_name() {
    let error = dial_opts_with(
        "ldaps://[fe80::1%eth0]:636",
        &[DialOpt::TLSConfig(tls::client_config())],
        |host, _, _| {
            assert_eq!(host, "fe80::1%eth0");
            Ok(TlsPeer::socket(false))
        },
        || unreachable!("the caller supplied a client configuration"),
    ).unwrap_err();

    assert!(is_error_with_code(&error, ERROR_NETWORK));
    assert!(error.to_string().contains("invalid TLS server name"));
}

#[test]
fn ldaps_refuses_a_certificate_outside_its_explicit_trust_store() {
    let unreadable = rustls::pki_types::CertificateDer::from(vec![0xff]);
    let config = tls_config_from_certificates(vec![unreadable]);
    let error = dial_opts_with(
        "ldaps://localhost",
        &[DialOpt::TLSConfig(config), DialOpt::Timeout(Duration::from_secs(5))],
        |_, _, _| Ok(TlsPeer::socket(false)),
        || unreachable!("the caller supplied a trust store"),
    ).unwrap_err();

    assert!(is_error_with_code(&error, ERROR_NETWORK));
    assert!(error.to_string().contains("TLS handshake failed"));
}

#[test]
fn ldaps_applies_the_explicit_skip_verification_option() {
    let empty = tls_config_with_roots(rustls::RootCertStore::empty());
    let deadline = Duration::from_secs(5);
    let connect: SocketConnector = |_, _, timeout| {
        assert_eq!(timeout, Some(Duration::from_secs(5)));
        Ok(TlsPeer::socket(false))
    };
    let mut connection = dial_opts_with(
        "ldaps://localhost",
        &[DialOpt::TLSConfig(empty), DialOpt::InsecureSkipVerify(true), DialOpt::Timeout(deadline)],
        connect,
        || unreachable!("verification was explicitly disabled"),
    ).unwrap();

    connection.bind("cn=admin", "secret").unwrap();
    let diagnostic = format!("{connection:?}");
    assert!(diagnostic.contains(r#"host: "localhost""#));
    assert!(diagnostic.contains("isTLS: true"));
    assert!(diagnostic.contains("open: true"));
}

#[test]
fn disabled_certificate_verification_still_verifies_tls12_handshake_signatures() {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let verifier = Arc::new(NoVerify(provider.signature_verification_algorithms));
    let config = Arc::new(rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS12]).unwrap()
        .dangerous().with_custom_certificate_verifier(verifier)
        .with_no_client_auth());

    let mut connection = dial_opts_with(
        "ldaps://localhost",
        &[DialOpt::TLSConfig(config)],
        |_, _, _| Ok(TlsPeer::socket(false)),
        || unreachable!("the caller supplied a TLS 1.2 configuration"),
    ).unwrap();

    let Some(ConnStream::Tls(stream)) = connection.stream.as_ref() else { panic!("expected an encrypted connection") };
    assert_eq!(stream.conn.protocol_version(), Some(rustls::ProtocolVersion::TLSv1_2));
    connection.bind("cn=admin", "secret").unwrap();
}

#[test]
fn start_tls_closes_the_plain_connection_when_it_cannot_verify_the_certificate() {
    let mut connection = start_tls_peer_connection();
    let empty = tls_config_with_roots(rustls::RootCertStore::empty());

    let error = connection.start_tls(empty).unwrap_err();

    assert!(is_error_with_code(&error, ERROR_NETWORK));
    assert!(error.to_string().contains("TLS handshake failed"));
    assert!(connection.is_closing());
}

#[test]
fn start_tls_upgrades_an_existing_connection_with_the_dialers_verification_setting() {
    let mut connection = dial_opts_with(
        "ldap://localhost",
        &[DialOpt::InsecureSkipVerify(true)],
        |_, _, _| Ok(TlsPeer::socket(true)),
        || unreachable!("the connection starts in plaintext"),
    ).unwrap();
    let empty = tls_config_with_roots(rustls::RootCertStore::empty());

    connection.start_tls(empty.clone()).unwrap();
    connection.bind("cn=admin", "secret").unwrap();
    let error = connection.start_tls(empty).unwrap_err();

    assert!(is_error_with_code(&error, ERROR_NETWORK));
    assert!(error.to_string().contains("ldap: already encrypted"));
}
