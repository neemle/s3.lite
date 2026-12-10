use super::*;

#[test]
fn paged_search_returns_references_when_the_server_ignores_paging() {
    let referral = "ldap://replica.example/dc=example";
    let reference = ber::tlv(0x73, &ber::oct(0x04, referral.as_bytes()));
    let replies = [
        fake::message(1, reference, Vec::new()),
        fake::message(1, fake::result_op(0x65, 0, "", ""), Vec::new()),
    ].concat();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let mut connection = Conn::with_test_stream(CapturedStream::new(replies, requests.clone()));
    let search = SearchRequest { base_dn: "dc=example".into(), filter: "(uid=alice)".into(), ..Default::default() };

    let result = connection.search_with_paging(&search, 10).unwrap();

    assert_eq!(result.referrals, [referral]);
    assert!(result.controls.is_empty());
    let request = requests.lock().unwrap();
    assert_eq!(ber::parse(&request).unwrap().1, request.len());
}

#[test]
fn direct_ldap_dial_rejects_invalid_addresses_before_connecting() {
    let roots = tls_config_with_roots(rustls::RootCertStore::empty());
    for error in [
        dial("udp", "directory.example:389").unwrap_err(),
        dial_tls("udp", "directory.example:636", roots.clone()).unwrap_err(),
    ] {
        assert!(is_error_with_code(&error, ERROR_NETWORK));
        assert!(error.to_string().contains("unsupported network"));
    }

    for error in [
        dial("tcp", "directory.example:not-a-port").unwrap_err(),
        dial_tls("tcp", "directory.example:not-a-port", roots).unwrap_err(),
    ] {
        assert!(is_error_with_code(&error, ERROR_NETWORK));
        assert!(error.to_string().contains("invalid digit"));
    }
}

#[test]
fn ldap_urls_only_use_the_default_ipv6_port_when_it_is_omitted() {
    let (_, host, port) = split_url("ldaps://[2001:db8::24]").unwrap();
    assert_eq!(host, "2001:db8::24");
    assert_eq!(port, 636);
    let (_, _, port) = split_url("ldaps://[2001:db8::24]:1636").unwrap();
    assert_eq!(port, 1636);

    for url in ["ldaps://[2001:db8::24]:1636x", "ldaps://[2001:db8::24]:65536"] {
        let error = split_url(url).unwrap_err();
        assert!(is_error_with_code(&error, ERROR_NETWORK));
        assert!(error.to_string().contains("invalid port"));
    }
    let error = split_url("ldaps://[2001:db8::24]1636").unwrap_err();
    assert!(is_error_with_code(&error, ERROR_NETWORK));
    assert!(error.to_string().contains("invalid URL"));

    for (url, detail) in [
        ("ldapi:///var/run/ldapi", "unix socket"),
        ("ldap://:389", "empty host"),
        ("ldap://[2001:db8::24", "invalid URL"),
    ] {
        let error = split_url(url).unwrap_err();
        assert!(is_error_with_code(&error, ERROR_NETWORK));
        assert!(error.to_string().contains(detail), "{error}");
    }
}

#[test]
fn ldaps_applies_the_connect_timeout_during_the_handshake() {
    let timeout = Duration::from_secs(30);
    let mut socket_timeout = Cell::new(None);

    handshake_with_timeout(
        &mut socket_timeout,
        Some(timeout),
        |socket, value| {
            socket.set(value);
            Ok(())
        },
        |socket| {
            assert_eq!(socket.get(), Some(timeout));
            Ok(())
        },
    )
    .unwrap();

    assert_eq!(socket_timeout.get(), None);
}

#[test]
fn ldaps_reports_an_error_arming_or_clearing_the_handshake_deadline() {
    let timeout = Duration::from_secs(30);
    for failure_at in [Some(timeout), None] {
        let mut handshakes = 0;
        let error = handshake_with_timeout(
            &mut handshakes,
            Some(timeout),
            |_, current| {
                if current == failure_at {
                    return Err(io::Error::new(io::ErrorKind::InvalidInput, "socket rejected the deadline"));
                }
                Ok(())
            },
            |count| {
                *count += 1;
                Ok(())
            },
        ).unwrap_err();

        assert!(is_error_with_code(&error, super::super::super::LDAP_RESULT_CONNECT_ERROR));
        assert!(error.to_string().contains("socket rejected the deadline"));
        assert_eq!(handshakes, usize::from(failure_at.is_none()));
    }
}
