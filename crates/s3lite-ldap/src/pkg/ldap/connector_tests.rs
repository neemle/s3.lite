use super::{Config, DirectoryIo, DnsConf, SRV, TlsConfig};
use crate::pkg::go_ldap::transport_tests::{CapturedStream, start_tls_peer_connection};
use crate::pkg::go_ldap::{Conn, DialOpt, is_error_with_code};
use crate::prelude::Result;
use anyhow::anyhow;
use s3lite_testkit::ldap_server::{ber, fake, tls};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::io::Cursor;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Debug, PartialEq, Eq)]
struct Lookup {
    nameservers: Vec<String>,
    service: String,
    transport: String,
    name: String,
}

pub(in crate::pkg::ldap) struct Directory {
    answer: RefCell<Option<Result<Vec<SRV>>>>,
    lookup: RefCell<Option<Lookup>>,
    connections: RefCell<VecDeque<Result<Conn>>>,
    dials: RefCell<Vec<(String, Vec<DialOpt>)>>,
}

impl Directory {
    pub(in crate::pkg::ldap) fn with_connections(connections: impl IntoIterator<Item = Result<Conn>>) -> Self {
        Self {
            answer: RefCell::new(None),
            lookup: RefCell::new(None),
            connections: RefCell::new(connections.into_iter().collect()),
            dials: RefCell::new(Vec::new()),
        }
    }
}

impl DirectoryIo for Directory {
    fn lookup_srv(&self, resolver: Option<&DnsConf>, service: &str, transport: &str, name: &str) -> Result<(String, Vec<SRV>)> {
        self.lookup.replace(Some(Lookup {
            nameservers: resolver.map_or_else(Vec::new, |conf| conf.servers.clone()),
            service: service.into(),
            transport: transport.into(),
            name: name.into(),
        }));
        self.answer.borrow_mut().take().expect("an SRV lookup was expected").map(|records| (String::new(), records))
    }

    fn dial_url(&self, url: &str, options: Vec<DialOpt>) -> Result<Conn> {
        self.dials.borrow_mut().push((url.into(), options));
        self.connections.borrow_mut().pop_front().expect("a dial was expected")
    }
}

fn open_conn() -> Conn {
    Conn::with_test_stream(Cursor::new(Vec::new()))
}

fn records() -> Vec<SRV> {
    vec![
        SRV { target: "primary.example.".into(), port: 1636, priority: 0, weight: 0 },
        SRV { target: "replica.example.".into(), port: 2636, priority: 10, weight: 0 },
    ]
}

#[test]
fn direct_directory_dial_selects_plain_or_implicit_tls_and_passes_the_timeout() {
    for (server_insecure, expected_url) in [
        (true, "ldap://directory.example:636"),
        (false, "ldaps://directory.example:636"),
    ] {
        let config = Config {
            enabled: true,
            server_addr: "directory.example".into(),
            server_insecure,
            tls: Some(TlsConfig { insecure_skip_verify: true, ..Default::default() }),
            ..Default::default()
        };
        let directory = Directory::with_connections([Ok(open_conn())]);

        let connection = config.open_connection_with(&directory).unwrap();

        assert!(!connection.is_closing());
        assert!(directory.lookup.borrow().is_none());
        let dials = directory.dials.borrow();
        let [(url, options)] = dials.as_slice() else { panic!("expected one dial") };
        assert_eq!(url, expected_url);
        assert!(matches!(options.first(), Some(DialOpt::Timeout(timeout)) if *timeout == Duration::from_secs(30)));
        assert_eq!(options.iter().any(|opt| matches!(opt, DialOpt::InsecureSkipVerify(true))), !server_insecure);
        assert_eq!(options.iter().any(|opt| matches!(opt, DialOpt::TLSConfig(_))), !server_insecure);
    }
}

#[test]
fn srv_dial_uses_the_pinned_resolver_then_tries_the_returned_directory_addresses() {
    let config = Config {
        enabled: true,
        server_addr: "directory.example".into(),
        srv_record_name: "ldaps".into(),
        resolver: Some(DnsConf::parse("nameserver 192.0.2.53", "host.example")),
        ..Default::default()
    };
    let directory = Directory::with_connections([Err(anyhow!("primary unavailable")), Ok(open_conn())]);
    directory.answer.replace(Some(Ok(records())));

    let connection = config.open_connection_with(&directory).unwrap();

    assert!(!connection.is_closing());
    assert_eq!(*directory.lookup.borrow(), Some(Lookup {
        nameservers: vec!["192.0.2.53:53".into()],
        service: "ldaps".into(),
        transport: "tcp".into(),
        name: "directory.example".into(),
    }));
    let dials = directory.dials.borrow();
    assert_eq!(dials.iter().map(|(url, _)| url.as_str()).collect::<Vec<_>>(), ["ldaps://primary.example:1636", "ldaps://replica.example:2636"]);
}

#[test]
fn raw_srv_lookup_reports_the_resolver_failure_and_skips_the_dial() {
    let config = Config {
        enabled: true,
        server_addr: "_ldap._tcp.directory.example".into(),
        srv_record_name: "on".into(),
        ..Default::default()
    };
    let directory = Directory::with_connections([]);
    directory.answer.replace(Some(Err(anyhow!("DNS server timed out"))));

    let error = config.open_connection_with(&directory).unwrap_err();

    assert_eq!(error.to_string(), "DNS SRV Record lookup error: DNS server timed out");
    assert_eq!(*directory.lookup.borrow(), Some(Lookup {
        nameservers: Vec::new(),
        service: String::new(),
        transport: String::new(),
        name: "_ldap._tcp.directory.example".into(),
    }));
    assert!(directory.dials.borrow().is_empty());
}

#[test]
fn srv_dial_reports_the_failure_from_each_directory_address() {
    let config = Config {
        enabled: true,
        server_addr: "directory.example".into(),
        srv_record_name: "ldap".into(),
        server_insecure: true,
        ..Default::default()
    };
    let directory = Directory::with_connections([Err(anyhow!("connection refused")), Err(anyhow!("timed out"))]);
    directory.answer.replace(Some(Ok(records())));

    let error = config.open_connection_with(&directory).unwrap_err();

    assert_eq!(error.to_string(), "could not connect to any LDAP server: Connect err to primary.example.:1636 - connection refused; Connect err to replica.example.:2636 - timed out");
}

#[test]
fn start_tls_takes_priority_and_unbinds_when_the_directory_rejects_the_upgrade() {
    let config = Config {
        enabled: true,
        server_addr: "directory.example:389".into(),
        server_insecure: true,
        server_start_tls: true,
        ..Default::default()
    };
    let response = fake::message(1, fake::result_op(0x78, 2, "", "StartTLS is disabled"), Vec::new());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let connection = Conn::with_test_stream(CapturedStream::new(response, requests.clone()));
    let directory = Directory::with_connections([Ok(connection)]);

    let error = config.open_connection_with(&directory).unwrap_err();

    assert!(is_error_with_code(&error, 2));
    assert!(error.to_string().contains("StartTLS is disabled"));
    assert_eq!(directory.dials.borrow()[0].0, "ldap://directory.example:389");
    let wire = requests.lock().unwrap();
    let (upgrade, size) = ber::parse(wire.as_slice()).unwrap();
    assert_eq!(upgrade.kids()[1].tag, 0x77);
    let (unbind, size_of_unbind) = ber::parse(&wire[size..]).unwrap();
    assert_eq!(unbind.kids()[1].tag, 0x42);
    assert_eq!(wire.len(), size + size_of_unbind);
}

#[test]
fn start_tls_uses_the_configured_trust_store_before_sending_credentials() {
    let config = Config {
        enabled: true,
        server_addr: "localhost:389".into(),
        server_start_tls: true,
        tls: Some(TlsConfig { root_c_as: Some(Arc::new(tls::roots())), ..Default::default() }),
        lookup_bind_dn: "cn=admin".into(),
        lookup_bind_password: "secret".into(),
        ..Default::default()
    };
    let directory = Directory::with_connections([Ok(start_tls_peer_connection())]);

    let mut connection = config.open_connection_with(&directory).unwrap();
    config.lookup_bind(&mut connection).unwrap();

    assert_eq!(directory.dials.borrow()[0].0, "ldap://localhost:389");
    let error = connection.start_tls(tls::client_config()).unwrap_err();
    assert!(error.to_string().contains("already encrypted"));
}

#[test]
fn start_tls_reports_a_failed_plain_connection_before_attempting_an_upgrade() {
    let config = Config {
        enabled: true,
        server_addr: "directory.example:389".into(),
        server_start_tls: true,
        ..Default::default()
    };
    let directory = Directory::with_connections([Err(anyhow!("connection refused"))]);

    let error = config.open_connection_with(&directory).unwrap_err();

    assert_eq!(error.to_string(), "connection refused");
    assert_eq!(directory.dials.borrow()[0].0, "ldap://directory.example:389");
}
