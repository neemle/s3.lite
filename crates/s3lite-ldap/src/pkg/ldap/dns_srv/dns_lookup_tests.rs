use super::{
    DnsConf, DnsTransport, SocketTransport, TcpOperations, UdpOperations, build_query, exchange_tcp_query,
    lookup_srv_with_transport, read_length_prefixed, read_name, receive_udp_reply,
};
use crate::pkg::go_ldap::transport_tests::CapturedStream;
use std::cell::RefCell;
use std::io::{self, Cursor};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Protocol {
    Udp,
    Tcp,
}

struct Script<F>(F);

impl<F> DnsTransport for Script<F>
where
    F: Fn(Protocol, SocketAddr, Duration, &[u8]) -> io::Result<Vec<u8>>,
{
    fn udp(&self, address: &SocketAddr, timeout: Duration, query: &[u8]) -> io::Result<Vec<u8>> {
        (self.0)(Protocol::Udp, *address, timeout, query)
    }

    fn tcp(&self, address: &SocketAddr, timeout: Duration, query: &[u8]) -> io::Result<Vec<u8>> {
        (self.0)(Protocol::Tcp, *address, timeout, query)
    }
}

fn response(query: &[u8], flags: u8, status: u8, records: &[(u16, u16, &str)]) -> Vec<u8> {
    let mut message = query.to_vec();
    message[2] = 0x80 | flags;
    message[3] = status;
    message[6..8].copy_from_slice(&(records.len() as u16).to_be_bytes());
    for &(priority, port, target) in records {
        message.extend_from_slice(&[0xc0, 12, 0, 33, 0, 1, 0, 0, 0, 60]);
        let mut data = Vec::new();
        data.extend_from_slice(&priority.to_be_bytes());
        data.extend_from_slice(&0u16.to_be_bytes());
        data.extend_from_slice(&port.to_be_bytes());
        for label in target.trim_end_matches('.').split('.') {
            data.push(u8::try_from(label.len()).unwrap());
            data.extend_from_slice(label.as_bytes());
        }
        data.push(0);
        message.extend_from_slice(&(data.len() as u16).to_be_bytes());
        message.extend(data);
    }
    message
}

#[test]
fn srv_lookup_moves_to_the_next_server_and_search_candidate() {
    let config = DnsConf::parse(
        "nameserver 192.0.2.53\nnameserver 198.51.100.53\n\
         search corp.example\noptions ndots:3 timeout:7 attempts:1",
        "worker",
    );
    let calls = RefCell::new(Vec::new());
    let transport = Script(|protocol, address: SocketAddr, timeout, query: &[u8]| {
        assert_eq!(protocol, Protocol::Udp);
        assert_eq!(timeout, Duration::from_secs(7));
        let (candidate, _) = read_name(query, 12).unwrap();
        calls.borrow_mut().push((address, candidate.clone()));
        if candidate == "_ldap._tcp.directory.corp.example." {
            let status = if address.ip().to_string() == "192.0.2.53" { 2 } else { 3 };
            return Ok(response(query, 0, status, &[]));
        }
        Ok(response(
            query,
            0,
            0,
            &[(20, 1636, "standby.example."), (10, 636, "primary.example.")],
        ))
    });

    let (owner, records) = lookup_srv_with_transport(&config, "ldap", "tcp", "directory", &transport).unwrap();

    assert_eq!(owner, "_ldap._tcp.directory.");
    let endpoints: Vec<_> = records
        .iter()
        .map(|record| (record.target.as_str(), record.port))
        .collect();
    assert_eq!(endpoints, [("primary.example.", 636), ("standby.example.", 1636)]);
    assert_eq!(
        calls
            .into_inner()
            .into_iter()
            .map(|(address, name)| (address.to_string(), name))
            .collect::<Vec<_>>(),
        [
            (
                "192.0.2.53:53".to_string(),
                "_ldap._tcp.directory.corp.example.".to_string()
            ),
            (
                "198.51.100.53:53".to_string(),
                "_ldap._tcp.directory.corp.example.".to_string()
            ),
            ("192.0.2.53:53".to_string(), "_ldap._tcp.directory.".to_string()),
        ]
    );
}

#[test]
fn truncated_srv_responses_repeat_the_same_query_over_tcp() {
    let config = DnsConf::parse("nameserver 192.0.2.53\noptions attempts:1", "worker");
    let saved_query = RefCell::new(Vec::new());
    let transport = Script(|protocol, _, _, query: &[u8]| match protocol {
        Protocol::Udp => {
            saved_query.replace(query.to_vec());
            Ok(response(query, 0x02, 0, &[]))
        }
        Protocol::Tcp => {
            assert_eq!(query, &*saved_query.borrow());
            Ok(response(query, 0, 0, &[(0, 389, "directory.example.")]))
        }
    });

    let (owner, records) = lookup_srv_with_transport(&config, "", "", "_ldap._tcp.example.", &transport).unwrap();

    assert_eq!(owner, "_ldap._tcp.example.");
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].target, "directory.example.");
    assert_eq!(records[0].port, 389);
}

#[test]
fn final_resolver_failure_includes_the_resolver_and_reason() {
    let config = DnsConf::parse(
        "nameserver 192.0.2.53\nnameserver 198.51.100.53\noptions attempts:1",
        "worker",
    );
    let transport = Script(|protocol, address: SocketAddr, _, query: &[u8]| {
        assert_eq!(protocol, Protocol::Udp);
        if address.ip().to_string() == "192.0.2.53" {
            return Ok(response(query, 0, 2, &[]));
        }
        Err(io::ErrorKind::TimedOut.into())
    });
    let error = lookup_srv_with_transport(&config, "", "", "directory.example.", &transport).unwrap_err();

    assert_eq!(
        error.to_string(),
        "lookup directory.example. on 198.51.100.53:53: i/o timeout"
    );
}

#[test]
fn invalid_srv_targets_report_a_directory_configuration_error() {
    let config = DnsConf::parse("nameserver 192.0.2.53\noptions attempts:1", "worker");
    let transport = Script(|_, _, _, query: &[u8]| Ok(response(query, 0, 0, &[(0, 389, "Server Room.example.")])));

    let error = lookup_srv_with_transport(&config, "", "", "directory.example.", &transport).unwrap_err();

    assert_eq!(
        error.to_string(),
        "lookup directory.example.: DNS response contained records which contain invalid names"
    );
}

#[test]
fn malformed_srv_owner_names_are_rejected_even_when_the_endpoint_is_valid() {
    let config = DnsConf::parse("nameserver 192.0.2.53\noptions attempts:1", "worker");
    let transport = Script(|_, _, _, query: &[u8]| {
        Ok(response(query, 0, 0, &[(0, 636, "directory.example.")]))
    });

    let error = lookup_srv_with_transport(&config, "", "", "directory floor.example.", &transport).unwrap_err();

    assert_eq!(error.to_string(), "lookup directory floor.example.: SRV header name is invalid");
}

#[test]
fn short_udp_dns_replies_are_reported_without_a_tcp_retry() {
    let config = DnsConf::parse("nameserver 192.0.2.53\noptions attempts:1", "worker");
    let transport = Script(|protocol, _, _, _query: &[u8]| {
        assert_eq!(protocol, Protocol::Udp);
        Ok(vec![0, 0])
    });

    let error = lookup_srv_with_transport(&config, "", "", "_ldap._tcp.example.", &transport).unwrap_err();

    assert_eq!(error.to_string(), "lookup _ldap._tcp.example. on 192.0.2.53:53: server misbehaving");
}

#[test]
fn dns_reply_with_a_truncated_question_reports_a_short_read() {
    let config = DnsConf::parse("nameserver 192.0.2.53\noptions attempts:1", "worker");
    let transport = Script(|_, _, _, query: &[u8]| Ok(query[..12].to_vec()));

    let error = lookup_srv_with_transport(&config, "ldap", "tcp", "example.", &transport).unwrap_err();

    assert_eq!(error.to_string(), "lookup _ldap._tcp.example. on 192.0.2.53:53: short read");
}

#[test]
fn dns_reply_with_incomplete_srv_endpoint_data_reports_a_short_read() {
    let config = DnsConf::parse("nameserver 192.0.2.53\noptions attempts:1", "worker");
    let transport = Script(|_, _, _, query: &[u8]| {
        let mut packet = response(query, 0, 0, &[(0, 636, "directory.example.")]);
        packet.truncate(query.len() + 14);
        Ok(packet)
    });

    let error = lookup_srv_with_transport(&config, "ldap", "tcp", "example.", &transport).unwrap_err();

    assert_eq!(error.to_string(), "lookup _ldap._tcp.example. on 192.0.2.53:53: short read");
}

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

fn udp_peer() -> UdpOperations<RefCell<Vec<u8>>> {
    UdpOperations {
        bind: |local| {
            assert_eq!(local, "[::]:0".parse().unwrap());
            Ok(RefCell::new(Vec::new()))
        },
        set_read_timeout: |_, timeout| {
            assert_eq!(timeout, Some(Duration::from_secs(7)));
            Ok(())
        },
        connect: |_, remote| {
            assert_eq!(remote, "[2001:db8::53]:53".parse().unwrap());
            Ok(())
        },
        send: |query, bytes| {
            query.borrow_mut().extend_from_slice(bytes);
            Ok(bytes.len())
        },
        receive: |query, buffer| {
            let packet = response(&query.borrow(), 0, 0, &[(0, 636, "directory.example.")]);
            buffer[..packet.len()].copy_from_slice(&packet);
            Ok(packet.len())
        },
    }
}

fn tcp_peer() -> TcpOperations<CapturedStream> {
    TcpOperations {
        connect: |address, timeout| {
            assert_eq!(*address, "[2001:db8::53]:53".parse().unwrap());
            assert_eq!(timeout, Duration::from_secs(7));
            let query = build_query(0x1234, "_ldap._tcp.example.").unwrap();
            let reply = response(&query, 0, 0, &[(0, 636, "directory.example.")]);
            let mut bytes = vec![0, u8::try_from(reply.len()).unwrap()];
            bytes.extend(reply);
            Ok(CapturedStream::new(bytes, Arc::default()))
        },
        set_read_timeout: |_, timeout| {
            assert_eq!(timeout, Some(Duration::from_secs(7)));
            Ok(())
        },
    }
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
