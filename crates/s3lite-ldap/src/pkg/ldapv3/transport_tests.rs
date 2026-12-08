use super::conn_stream::{ConnStream, Socket};
use super::no_verify::NoVerify;
use super::tls_dial::{
    connect_any_with, connect_tcp_with, dial_direct_with, dial_opts_with, dial_resolved_with,
    tls_config_from_certificates, tls_config_with_roots,
};
use super::{
    CONTROL_TYPE_PAGING, Conn, DialOpt, ERROR_EMPTY_PASSWORD, ERROR_NETWORK, LDAP_RESULT_CONNECT_ERROR,
    LDAP_RESULT_INVALID_CREDENTIALS, SCOPE_WHOLE_SUBTREE, SearchRequest, get_ldap_error,
    is_error_with_code,
};
use s3lite_testkit::ldap_server::{ber, fake, tls};
use std::cell::Cell;
use std::io::{self, Cursor, Read, Write};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

type SocketConnector = fn(&str, u16, Option<Duration>) -> anyhow::Result<Socket>;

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

pub(crate) struct CapturedStream {
    replies: Cursor<Vec<u8>>,
    requests: Arc<Mutex<Vec<u8>>>,
    write_error: Option<io::ErrorKind>,
}

impl CapturedStream {
    pub(crate) fn new(replies: Vec<u8>, requests: Arc<Mutex<Vec<u8>>>) -> Self {
        Self { replies: Cursor::new(replies), requests, write_error: None }
    }

    pub(crate) fn rejecting_writes(kind: io::ErrorKind) -> Self {
        Self {
            write_error: Some(kind),
            ..Self::new(Vec::new(), Arc::default())
        }
    }
}

impl Read for CapturedStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.replies.read(buffer)
    }
}

impl Write for CapturedStream {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        if let Some(kind) = self.write_error {
            return Err(kind.into());
        }
        self.requests.lock().unwrap().write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn bind_response(id: i64, valid: bool) -> Vec<u8> {
    let (code, message) = if valid { (0, "") } else { (49, "bad credentials") };
    fake::message(id, fake::result_op(0x61, code, "", message), Vec::new())
}

fn search_page(id: i64, dn: &str, cookie: &[u8]) -> Vec<u8> {
    let attribute = ber::seq(&[ber::oct(0x04, b"cn"), ber::tlv(0x31, &ber::oct(0x04, b"Name"))]);
    let entry = ber::tlv(0x64, &ber::cat(&[ber::oct(0x04, dn.as_bytes()), ber::seq(&[attribute])]));
    [
        fake::message(id, entry, Vec::new()),
        fake::message(id, fake::result_op(0x65, 0, "", ""), fake::paging_control(cookie)),
    ].concat()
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

struct TlsPeer {
    tls: rustls::ServerConnection,
    bytes_for_client: Cursor<Vec<u8>>,
    requests: Vec<u8>,
    waits_for_start_tls: bool,
}

impl TlsPeer {
    fn socket(waits_for_start_tls: bool) -> Socket {
        Socket::in_memory(Self {
            tls: rustls::ServerConnection::new(tls::server_config()).unwrap(),
            bytes_for_client: Cursor::new(Vec::new()),
            requests: Vec::new(),
            waits_for_start_tls,
        })
    }

    fn answer_binds(&mut self) -> io::Result<()> {
        if let Err(error) = self.tls.reader().read_to_end(&mut self.requests)
            && error.kind() != io::ErrorKind::WouldBlock
        {
            return Err(error);
        }
        while let Some((message, size)) = ber::parse(&self.requests) {
            let fields = message.kids();
            if fields[1].tag == 0x60 {
                let bind = fields[1].kids();
                let response = bind_response(fields[0].int(), bind[2].content == b"secret");
                self.tls.writer().write_all(&response)?;
            }
            drop(self.requests.drain(..size));
        }
        Ok(())
    }
}

impl Read for TlsPeer {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.bytes_for_client.read(buffer)
    }
}

impl Write for TlsPeer {
    fn write(&mut self, mut bytes: &[u8]) -> io::Result<usize> {
        if self.waits_for_start_tls {
            let (message, size) = ber::parse(bytes).expect("StartTLS sends an LDAP message");
            let fields = message.kids();
            assert_eq!(fields[1].tag, 0x77);
            assert_eq!(fields[1].kids()[0].text(), fake::START_TLS_OID);
            let response = fake::message(fields[0].int(), fake::result_op(0x78, 0, "", ""), Vec::new());
            self.bytes_for_client.get_mut().extend(response);
            self.waits_for_start_tls = false;
            return Ok(size);
        }

        let read = self.tls.read_tls(&mut bytes)?;
        self.tls.process_new_packets().map_err(io::Error::other)?;
        if !self.tls.is_handshaking() {
            self.answer_binds()?;
        }
        while self.tls.wants_write() {
            self.tls.write_tls(self.bytes_for_client.get_mut())?;
        }
        Ok(read)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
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
        Err(super::new_error(LDAP_RESULT_CONNECT_ERROR, "connection refused"))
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

pub(crate) fn start_tls_peer_connection() -> Conn {
    dial_opts_with(
        "ldap://localhost",
        &[],
        |_, _, _| Ok(TlsPeer::socket(true)),
        || unreachable!("the connection starts in plaintext"),
    ).unwrap()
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
