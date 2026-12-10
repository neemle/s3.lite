use super::*;

#[test]
fn dns_lookup_reports_failures_before_udp_and_after_tcp_fallback() {
    let mut config = DnsConf::parse("nameserver 192.0.2.53\noptions attempts:1", "worker");
    let transport = Script(|protocol, _, _, query: &[u8]| match protocol {
        Protocol::Udp => Ok(response(query, 0x02, 0, &[])),
        Protocol::Tcp => Err(io::ErrorKind::TimedOut.into()),
    });
    let error = lookup_srv_with_transport(&config, "ldap", "tcp", "example.", &transport).unwrap_err();
    assert_eq!(error.to_string(), "lookup _ldap._tcp.example. on 192.0.2.53:53: i/o timeout");

    config.servers[0] = "192.0.2.53:bad-port".into();
    let transport = Script(|_, _, _, _query: &[u8]| unreachable!("server address validation failed"));
    let error = lookup_srv_with_transport(&config, "ldap", "tcp", "example.", &transport).unwrap_err();
    assert!(error.to_string().starts_with("lookup _ldap._tcp.example. on 192.0.2.53:bad-port:"));
    assert!(error.to_string().contains("invalid port"));
}

#[test]
fn an_explicit_resolver_without_servers_returns_a_lookup_error() {
    let mut config = DnsConf::parse("options attempts:1", "worker.");
    assert!(config.search.is_empty(), "a rooted single-label hostname has no search suffix");
    config.servers.clear();
    let transport = Script(|_, _, _, _query: &[u8]| unreachable!("no server was configured"));

    let error = lookup_srv_with_transport(&config, "ldap", "tcp", "example.", &transport).unwrap_err();

    assert_eq!(error.to_string(), "lookup _ldap._tcp.example.: no such host");
}

#[test]
fn a_protocol_without_a_service_is_still_a_service_discovery_query() {
    let config = DnsConf::parse("nameserver 192.0.2.53\noptions attempts:1", "worker");
    let transport = Script(|protocol, _, _, query: &[u8]| {
        assert_eq!(protocol, Protocol::Udp);
        assert_eq!(read_name(query, 12).unwrap().0, "_._tcp.example.");
        Ok(response(query, 0, 3, &[]))
    });

    let error = lookup_srv_with_transport(&config, "", "tcp", "example.", &transport).unwrap_err();

    assert_eq!(error.to_string(), "lookup _._tcp.example. on 192.0.2.53:53: no such host");
}

#[test]
fn tcp_dns_frame_reader_returns_one_message_and_rejects_a_partial_frame() {
    let mut input = Cursor::new([0, 3, 1, 2, 3, 0, 2, 4, 5]);
    assert_eq!(read_length_prefixed(&mut input).unwrap(), [1, 2, 3]);
    assert_eq!(read_length_prefixed(&mut input).unwrap(), [4, 5]);
    assert_eq!(
        read_length_prefixed(&mut input).unwrap_err().kind(),
        io::ErrorKind::UnexpectedEof
    );

    let mut partial = Cursor::new([0, 3, 1, 2]);
    assert_eq!(
        read_length_prefixed(&mut partial).unwrap_err().kind(),
        io::ErrorKind::UnexpectedEof
    );
}

#[test]
fn tcp_dns_exchange_writes_a_length_prefix_and_reads_one_reply() {
    let query = build_query(0x1234, "_ldap._tcp.example.").unwrap();
    let reply = response(&query, 0, 0, &[(0, 636, "directory.example.")]);
    let mut framed_reply = vec![0, u8::try_from(reply.len()).unwrap()];
    framed_reply.extend_from_slice(&reply);
    let requests = Arc::new(Mutex::new(Vec::new()));
    let mut stream = CapturedStream::new(framed_reply, requests.clone());

    let received = exchange_tcp_query(&mut stream, &query).unwrap();

    assert_eq!(received, reply);
    let sent = requests.lock().unwrap();
    assert_eq!(sent[0..2], [0, u8::try_from(query.len()).unwrap()]);
    assert_eq!(sent[2..], query);
}

#[test]
fn udp_dns_exchange_preserves_the_datagram_and_propagates_a_read_timeout() {
    let query = build_query(0x1234, "_ldap._tcp.example.").unwrap();
    let reply = response(&query, 0, 0, &[(0, 636, "directory.example.")]);

    let received = receive_udp_reply(|buffer| {
        buffer[..reply.len()].copy_from_slice(&reply);
        Ok(reply.len())
    }).unwrap();
    let timeout = receive_udp_reply(|_| Err(io::ErrorKind::TimedOut.into())).unwrap_err();

    assert_eq!(received, reply);
    assert_eq!(timeout.kind(), io::ErrorKind::TimedOut);
}

#[test]
fn dns_socket_transport_applies_timeouts_and_returns_the_same_reply_over_udp_and_tcp() {
    let transport = SocketTransport { udp: udp_peer(), tcp: tcp_peer() };
    let address = "[2001:db8::53]:53".parse().unwrap();
    let timeout = Duration::from_secs(7);
    let query = build_query(0x1234, "_ldap._tcp.example.").unwrap();
    let expected = response(&query, 0, 0, &[(0, 636, "directory.example.")]);

    assert_eq!(transport.udp(&address, timeout, &query).unwrap(), expected);
    assert_eq!(transport.tcp(&address, timeout, &query).unwrap(), expected);

    let mut udp = udp_peer();
    udp.receive = |_, _| Err(io::ErrorKind::TimedOut.into());
    let transport = SocketTransport { udp, tcp: tcp_peer() };
    assert_eq!(transport.udp(&address, timeout, &query).unwrap_err().kind(), io::ErrorKind::TimedOut);
}

#[test]
fn dns_socket_transport_propagates_failures_to_open_configure_connect_and_send() {
    let address = "[2001:db8::53]:53".parse().unwrap();
    let timeout = Duration::from_secs(7);
    let query = build_query(0x1234, "_ldap._tcp.example.").unwrap();
    for failure in ["bind", "timeout", "connect", "send"] {
        let mut udp = udp_peer();
        match failure {
            "bind" => udp.bind = |_| Err(io::Error::other("bind")),
            "timeout" => udp.set_read_timeout = |_, _| Err(io::Error::other("timeout")),
            "connect" => udp.connect = |_, _| Err(io::Error::other("connect")),
            "send" => udp.send = |_, _| Err(io::Error::other("send")),
            _ => unreachable!(),
        }
        udp.receive = |_, _| unreachable!("failed setup does not wait for a reply");
        let transport = SocketTransport { udp, tcp: tcp_peer() };
        assert_eq!(transport.udp(&address, timeout, &query).unwrap_err().to_string(), failure);
    }
}

#[test]
fn dns_socket_transport_reports_a_refused_tcp_connection() {
    let address = "[2001:db8::53]:53".parse().unwrap();
    let query = build_query(0x1234, "_ldap._tcp.example.").unwrap();
    let mut tcp = tcp_peer();
    tcp.connect = |_, _| Err(io::ErrorKind::ConnectionRefused.into());
    let transport = SocketTransport { udp: udp_peer(), tcp };

    let error = transport.tcp(&address, Duration::from_secs(7), &query).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::ConnectionRefused);
}

#[test]
fn dns_tcp_exchange_reports_an_interrupted_write() {
    let query = build_query(0x1234, "_ldap._tcp.example.").unwrap();
    let mut disconnected = CapturedStream::rejecting_writes(io::ErrorKind::BrokenPipe);
    let error = exchange_tcp_query(&mut disconnected, &query).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
}
