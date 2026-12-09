use super::*;

#[test]
fn tcp_dial_falls_back_then_reports_the_last_error_if_no_address_accepts() {
    let ipv6: SocketAddr = "[::1]:389".parse().unwrap();
    let ipv4: SocketAddr = "127.0.0.1:389".parse().unwrap();
    let timeout = Some(Duration::from_secs(2));
    let mut attempted = Vec::new();
    let no_delay = Cell::new(None);
    let accept_ipv4 = Cell::new(true);
    let mut connect = |address: &SocketAddr, deadline| {
        attempted.push((*address, deadline));
        if *address == ipv6 {
            Err(io::ErrorKind::ConnectionRefused.into())
        } else if accept_ipv4.get() {
            Ok(*address)
        } else {
            Err(io::ErrorKind::TimedOut.into())
        }
    };
    let set_no_delay = |address: &SocketAddr, enabled| {
        no_delay.set(Some((*address, enabled)));
        Ok(())
    };

    let connected = connect_any_with(&[ipv6, ipv4], timeout, &mut connect, &set_no_delay).unwrap();
    assert_eq!(connected, ipv4);
    assert_eq!(no_delay.get(), Some((ipv4, true)));

    no_delay.set(None);
    accept_ipv4.set(false);
    let error = connect_any_with(&[ipv6, ipv4], timeout, &mut connect, &set_no_delay).unwrap_err();
    assert!(is_error_with_code(&error, LDAP_RESULT_CONNECT_ERROR));
    let last = io::Error::from(io::ErrorKind::TimedOut).to_string();
    assert_eq!(get_ldap_error(&error).unwrap().err.as_deref(), Some(last.as_str()));
    assert_eq!(no_delay.get(), None);
    assert_eq!(attempted, [(ipv6, timeout), (ipv4, timeout), (ipv6, timeout), (ipv4, timeout)]);
}

#[test]
fn tcp_connect_uses_a_timed_dial_only_when_a_deadline_is_present() {
    let address = "192.0.2.21:389".parse().unwrap();
    let timeout = Duration::from_secs(5);
    let blocking = |address| Ok((address, None));
    let timed = |address: &SocketAddr, timeout| Ok((*address, Some(timeout)));

    assert_eq!(connect_tcp_with(&address, None, blocking, timed).unwrap(), (address, None));
    assert_eq!(
        connect_tcp_with(&address, Some(timeout), blocking, timed).unwrap(),
        (address, Some(timeout)),
    );
}

#[test]
fn ldap_dial_passes_addresses_in_resolution_order_and_skips_failed_resolution() {
    let addresses = vec!["[2001:db8::5]:389".parse().unwrap(), "192.0.2.5:389".parse().unwrap()];
    let mut socket = dial_resolved_with(Ok(addresses.into_iter()), Some(Duration::from_secs(3)), |addresses, timeout| {
        assert_eq!(addresses.iter().map(SocketAddr::port).collect::<Vec<_>>(), [389, 389]);
        assert!(addresses[0].is_ipv6());
        assert!(addresses[1].is_ipv4());
        assert_eq!(timeout, Some(Duration::from_secs(3)));
        Ok(Socket::in_memory(Cursor::new(b"directory".to_vec())))
    }).unwrap();
    let mut reply = String::new();
    socket.read_to_string(&mut reply).unwrap();
    assert_eq!(reply, "directory");

    let resolution = Err::<std::vec::IntoIter<SocketAddr>, _>(io::Error::other("name did not resolve"));
    let error = dial_resolved_with(resolution, None, |_, _| unreachable!("resolution failed"))
        .err().expect("the resolution error is returned");
    assert_eq!(get_ldap_error(&error).unwrap().result_code, LDAP_RESULT_CONNECT_ERROR);
    assert_eq!(get_ldap_error(&error).unwrap().unwrap(), Some("name did not resolve"));
}

#[test]
fn ldap_bind_paging_and_unbind_work_through_the_in_memory_connection() {
    let first_dn = "uid=a,dc=example,dc=org";
    let second_dn = "uid=b,dc=example,dc=org";
    let replies = [bind_response(1, false), bind_response(2, true), search_page(3, first_dn, b"next"), search_page(4, second_dn, b"")].concat();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let stream = CapturedStream::new(replies, requests.clone());
    let timeout = Duration::from_secs(5);
    let mut connection = dial_opts_with(
        "ldap://directory.example",
        &[DialOpt::Timeout(timeout)],
        |host, port, deadline| {
            assert_eq!((host, port, deadline), ("directory.example", 389, Some(timeout)));
            Ok(Socket::in_memory(stream))
        },
        || unreachable!("plain LDAP does not load a TLS configuration"),
    ).unwrap();

    assert!(is_error_with_code(&connection.bind("cn=admin", "").unwrap_err(), ERROR_EMPTY_PASSWORD));
    assert!(is_error_with_code(&connection.bind("cn=admin", "wrong").unwrap_err(), LDAP_RESULT_INVALID_CREDENTIALS));
    connection.bind("cn=admin", "secret").unwrap();
    let result = connection.search_with_paging(&SearchRequest {
        base_dn: "dc=example,dc=org".into(),
        scope: SCOPE_WHOLE_SUBTREE,
        filter: "(uid=*)".into(),
        ..Default::default()
    }, 1).unwrap();
    assert_eq!(result.entries.iter().map(|entry| entry.dn.as_str()).collect::<Vec<_>>(), [first_dn, second_dn]);
    assert_eq!(result.entries[1].attributes[0].values, ["Name"]);
    connection.close().unwrap();
    assert!(connection.is_closing());

    let wire = requests.lock().unwrap();
    let mut wire = wire.as_slice();
    let mut operations = Vec::new();
    let mut cookies = Vec::new();
    while let Some((message, size)) = ber::parse(wire) {
        let fields = message.kids();
        operations.push((fields[0].int(), fields[1].tag));
        if fields[1].tag == 0x63 {
            let search = fields[1].kids();
            assert_eq!(search[0].text(), "dc=example,dc=org");
            assert_eq!(search[6].tag, 0x87);
            let controls = fields[2].kids();
            let paging = controls[0].kids();
            assert_eq!(paging[0].text(), CONTROL_TYPE_PAGING);
            let value = ber::parse(&paging[1].content).unwrap().0.kids();
            assert_eq!(value[0].int(), 1);
            cookies.push(value[1].content.clone());
        }
        wire = &wire[size..];
    }
    assert!(wire.is_empty());
    assert_eq!(operations, [(1, 0x60), (2, 0x60), (3, 0x63), (4, 0x63), (5, 0x42)]);
    assert_eq!(cookies, [Vec::new(), b"next".to_vec()]);
}

#[test]
fn paged_search_preserves_the_response_control_from_every_page() {
    let replies = [
        search_page(1, "uid=a,dc=example,dc=org", b"next"),
        search_page(2, "uid=b,dc=example,dc=org", b""),
    ].concat();
    let mut connection = Conn::with_test_stream(CapturedStream::new(replies, Arc::new(Mutex::new(Vec::new()))));
    let request = SearchRequest {
        base_dn: "dc=example,dc=org".into(),
        scope: SCOPE_WHOLE_SUBTREE,
        filter: "(uid=*)".into(),
        ..Default::default()
    };

    let result = connection.search_with_paging(&request, 1).unwrap();

    let controls = result.controls.iter().map(|control| control.get_control_type()).collect::<Vec<_>>();
    assert_eq!(controls, [CONTROL_TYPE_PAGING, CONTROL_TYPE_PAGING]);
}

#[test]
fn ldaps_negotiates_with_the_default_trust_configuration() {
    let timeout = Duration::from_secs(5);
    let mut connection = dial_opts_with(
        "ldaps://localhost",
        &[DialOpt::Timeout(timeout)],
        |host, port, deadline| {
            assert_eq!((host, port, deadline), ("localhost", 636, Some(timeout)));
            Ok(TlsPeer::socket(false))
        },
        tls::client_config,
    ).unwrap();

    connection.bind("cn=admin", "secret").unwrap();
    let error = connection.bind("cn=admin", "wrong").unwrap_err();
    assert!(is_error_with_code(&error, LDAP_RESULT_INVALID_CREDENTIALS));
    connection.close().unwrap();
    assert!(connection.is_closing());
}

#[test]
fn zero_dial_timeout_clears_an_earlier_deadline() {
    let mut connection = dial_opts_with(
        "ldaps://localhost",
        &[DialOpt::Timeout(Duration::from_secs(5)), DialOpt::Timeout(Duration::ZERO)],
        |host, port, deadline| {
            assert_eq!((host, port, deadline), ("localhost", 636, None));
            Ok(TlsPeer::socket(false))
        },
        tls::client_config,
    ).unwrap();

    connection.bind("cn=admin", "secret").unwrap();
}
