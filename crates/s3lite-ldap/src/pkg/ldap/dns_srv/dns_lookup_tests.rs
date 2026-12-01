use super::{DnsConf, DnsTransport, lookup_srv_with_transport, read_length_prefixed, read_name};
use std::cell::RefCell;
use std::io::{self, Cursor};
use std::net::SocketAddr;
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
