use crate::fake::*;
use crate::{dnsstub, testdir, tls};
use crate::testdir::{ALICE, BOB, GROUPS, PEOPLE, PEOPLE2, SVC_DN, SVC_PW};
use s3lite_ldap::pkg::{go_ldap, ldap};
use s3lite_ldap::pkg::ldap::{Config, TlsConfig, Validation, dns_srv};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use crate::config::constants::GROUP_FILTER;

pub(super) fn cfg(srv: &Server) -> Config {
    Config {
        enabled: true,
        server_addr: srv.addr(),
        server_insecure: true,
        lookup_bind_dn: SVC_DN.into(),
        lookup_bind_password: SVC_PW.into(),
        user_dn_search_base_dist_name: PEOPLE.into(),
        user_dn_search_filter: "(uid=%s)".into(),
        user_dn_attributes: "cn, mail".into(),
        group_search_base_dist_name: GROUPS.into(),
        group_search_filter: GROUP_FILTER.into(),
        ..Default::default()
    }
}

fn trusting() -> TlsConfig {
    TlsConfig { root_c_as: Some(Arc::new(tls::roots())), ..Default::default() }
}

/// An address nothing listens on, a different one on every call. Ports below 1024 are never handed out as ephemeral ports,
/// so no parallel test (they all bind port 0) can take the address between this call and the connect, which a port that was
/// bound and released here could be.
pub(super) fn closed_addr() -> String {
    static NEXT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(1);
    format!("127.0.0.1:{}", NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst))
}

fn code_of(error: &anyhow::Error) -> u16 {
    go_ldap::get_ldap_error(error).unwrap_or_else(|| panic!("not an LDAP error: {}", error)).result_code
}

pub(super) fn expect_ok(validation: &Validation) {
    assert!(validation.is_ok(), "{}", validation.format_error());
}

pub(super) fn verdict(config: &mut Config) -> (ldap::ResultKind, String) {
    let ensure_valid = config.ensure_valid();
    (ensure_valid.result, ensure_valid.detail)
}

// ------------------------------------------------------------------------------------------------
// Connect
// ------------------------------------------------------------------------------------------------

#[test]
fn connect_needs_an_enabled_config_and_a_known_srv_mode() {
    let mut config = Config::default();
    assert_eq!(config.open_connection().unwrap_err().to_string(), "ldap is not configured");
    config.enabled = true;
    config.srv_record_name = "bogus".into();
    assert_eq!(config.open_connection().unwrap_err().to_string(), "invalid SRV Record Name parameter");
}

#[test]
fn connect_plain_and_address_forms() {
    let srv = Server::dir(testdir::standard());
    let config = cfg(&srv);
    let mut connection = config.open_connection().expect("plain text allowed by ServerInsecure");
    config.lookup_bind(&mut connection).unwrap();
    assert_eq!(srv.binds(), vec![(SVC_DN.to_string(), SVC_PW.to_string())]);

    let mut bad = cfg(&srv);
    bad.server_addr = "[::1".into();
    assert!(bad.open_connection().unwrap_err().to_string().contains("missing ']' in address"));
    bad.server_addr = "a:b:c:1".into();
    assert!(bad.open_connection().unwrap_err().to_string().contains("too many colons in address"));
    bad.server_addr = closed_addr();
    assert_eq!(code_of(&bad.open_connection().unwrap_err()), go_ldap::LDAP_RESULT_CONNECT_ERROR);
    bad.server_addr = String::new();
    assert!(bad.open_connection().is_err(), "an empty address is no host");
}

#[test]
fn connect_reports_a_refused_dial_and_a_malformed_address() {
    let mut config = Config { enabled: true, server_start_tls: true, server_addr: closed_addr(), ..Default::default() };
    assert!(config.open_connection().is_err(), "nobody listens: the StartTLS dial fails");
    config.server_addr = "[::1".into();
    assert!(config.open_connection().is_err(), "an address that cannot be split");
}

#[test]
fn connect_without_a_port_uses_636() {
    let config = Config { enabled: true, server_addr: "127.0.0.1".into(), server_insecure: true, ..Default::default() };
    match Server::dir_on(636, testdir::standard()) {
        Some(srv) => {
            let mut connection = config.open_connection().expect("the default port is 636");
            connection.bind(SVC_DN, SVC_PW).unwrap();
            assert_eq!(srv.binds().len(), 1);
        }
        None => assert_eq!(code_of(&config.open_connection().unwrap_err()), go_ldap::LDAP_RESULT_CONNECT_ERROR, "636 cannot be served here, nobody answers"),
    }
}

#[test]
fn connect_over_ldaps() {
    let srv = Server::dir_ldaps(testdir::standard());
    let mut config = Config { enabled: true, server_addr: srv.addr(), tls: Some(trusting()), lookup_bind_dn: SVC_DN.into(), lookup_bind_password: SVC_PW.into(), ..Default::default() };
    let mut connection = config.open_connection().expect("trusted CA");
    config.lookup_bind(&mut connection).unwrap();

    // the server name of the configuration is replaced by the host that is dialed
    let mut tls_config = trusting();
    tls_config.server_name = "wrong.example.net".into();
    config.tls = Some(tls_config);
    config.open_connection().expect("the SNI/verification name comes from the address");

    config.tls = None;
    let error = config.open_connection().unwrap_err();
    assert!(error.to_string().contains("TLS handshake failed"), "an empty trust store rejects the test CA: {}", error);
    config.tls = Some(TlsConfig { insecure_skip_verify: true, ..Default::default() });
    config.open_connection().expect("verification switched off");
}

#[test]
fn connect_with_start_tls() {
    let srv = Server::dir_starttls(testdir::standard());
    let mut config = Config { enabled: true, server_addr: srv.addr(), server_start_tls: true, tls: Some(trusting()), ..Default::default() };
    config.open_connection().expect("StartTLS with a trusted CA");
    // StartTLS wins over ServerInsecure
    config.server_insecure = true;
    config.open_connection().expect("still StartTLS");
    let exts = srv.requests().iter().filter(|value| matches!(&value.op, Op::Extended { oid } if oid == START_TLS_OID)).count();
    assert_eq!(exts, 2);
    config.tls = Some(TlsConfig { insecure_skip_verify: true, ..Default::default() });
    config.server_insecure = false;
    config.open_connection().expect("StartTLS without verification");
    config.tls = None;
    assert!(config.open_connection().unwrap_err().to_string().contains("TLS handshake failed"));

    // a server without StartTLS: the error comes back and the half-open connection is closed
    let plain = Server::dir(testdir::standard());
    let config = Config { enabled: true, server_addr: plain.addr(), server_start_tls: true, tls: Some(trusting()), ..Default::default() };
    let error = config.open_connection().unwrap_err();
    assert_eq!(code_of(&error), 2, "{}", error);
    std::thread::sleep(Duration::from_millis(200));
    assert!(plain.requests().iter().any(|value| matches!(value.op, Op::Unbind)), "the failed connection is closed properly");
}

#[test]
fn tls_config_converts_to_rustls() {
    assert!(TlsConfig::default().to_rustls().alpn_protocols.is_empty(), "no roots: an empty store");
    assert!(trusting().to_rustls().alpn_protocols.is_empty());
    let duplicate = Config::default().duplicate();
    assert!(!duplicate.enabled && duplicate.server_addr.is_empty() && duplicate.tls.is_none());
    let srv = Server::dir(testdir::standard());
    assert_eq!(cfg(&srv).duplicate().server_addr, srv.addr());
}

// ------------------------------------------------------------------------------------------------
// DNS SRV
// ------------------------------------------------------------------------------------------------

// The resolver of a Config is its own: the tests no longer serialize on a process-wide override.
pub(super) fn with_resolver<R>(server: String, f: impl FnOnce(Option<dns_srv::DnsConf>) -> R) -> R {
    f(Some(dns_srv::DnsConf { servers: vec![server], search: vec![], ndots: 1, timeout: Duration::from_secs(2), attempts: 1 }))
}

pub(super) fn srv_cfg(mode: &str, resolver: &Option<dns_srv::DnsConf>) -> Config {
    Config { enabled: true, server_addr: "example.com".into(), srv_record_name: mode.into(), server_insecure: true, lookup_bind_dn: SVC_DN.into(), lookup_bind_password: SVC_PW.into(), resolver: resolver.clone(), ..Default::default() }
}

#[test]
fn connect_through_srv_records() {
    let srv = Server::dir(testdir::standard());
    let (stub, log) = dnsstub::logged_stub(vec![(1, 1, srv.port, "localhost.".into())], 0);
    with_resolver(stub, |item| {
        let config = srv_cfg("ldap", &item);
        let mut connection = config.open_connection().expect("the SRV target is dialed on its own port");
        config.lookup_bind(&mut connection).unwrap();
        let mut config = srv_cfg("on", &item);
        config.open_connection().expect("service-less lookup of the name itself");
        config.srv_record_name = "ldaps".into();
        config.open_connection().expect("the service name only selects the DNS name, TLS comes from the configuration");
    });
    assert_eq!(log.lock().unwrap().clone(), vec!["_ldap._tcp.example.com.", "example.com.", "_ldaps._tcp.example.com."]);
    assert_eq!(srv.binds().len(), 1);
}

#[test]
fn srv_targets_work_with_tls_names() {
    let srv = Server::dir_ldaps(testdir::standard());
    let stub = dnsstub::stub(vec![(1, 1, srv.port, "localhost.".into())], 0);
    with_resolver(stub, |item| {
        let mut config = srv_cfg("ldaps", &item);
        config.server_insecure = false;
        config.tls = Some(trusting());
        let mut connection = config.open_connection().expect("the SRV target `localhost.` is dialed and verified as `localhost`");
        config.lookup_bind(&mut connection).unwrap();
    });
}

#[test]
fn srv_failover_and_failures() {
    let live = Server::dir(testdir::standard());
    let dead: u16 = closed_addr().rsplit(':').next().unwrap().parse().unwrap();
    // priority order decides: the dead server is tried first, the live one second
    let stub = dnsstub::stub(vec![(2, 1, live.port, "localhost.".into()), (1, 1, dead, "localhost.".into())], 0);
    with_resolver(stub, |item| {
        let config = srv_cfg("ldap", &item);
        let mut connection = config.open_connection().expect("falls through to the second record");
        config.lookup_bind(&mut connection).unwrap();
    });
    assert_eq!(live.binds().len(), 1);

    let dead2: u16 = closed_addr().rsplit(':').next().unwrap().parse().unwrap();
    let stub = dnsstub::stub(vec![(1, 1, dead, "localhost.".into()), (2, 1, dead2, "localhost.".into())], 0);
    let entry = with_resolver(stub, |item| srv_cfg("ldap", &item).open_connection().unwrap_err());
    let text = entry.to_string();
    assert!(text.starts_with("could not connect to any LDAP server: Connect err to localhost.:"), "{}", text);
    assert!(text.contains(&format!("localhost.:{} - ", dead)) && text.contains(&format!("; Connect err to localhost.:{} - ", dead2)), "{}", text);

    let stub = dnsstub::stub(vec![], 3);
    let entry = with_resolver(stub.clone(), |item| srv_cfg("ldap", &item).open_connection().unwrap_err());
    assert_eq!(entry.to_string(), format!("DNS SRV Record lookup error: lookup _ldap._tcp.example.com on {}: no such host", stub));
}

#[test]
fn the_system_resolver_is_used_without_a_configured_one() {
    // A name longer than a DNS name can be has no candidate to ask for: the lookup fails before any server is asked.
    let mut config = srv_cfg("ldap", &None);
    config.server_addr = format!("{}.example.com", "a".repeat(260));
    let error = config.open_connection().unwrap_err();
    assert!(error.to_string().starts_with("DNS SRV Record lookup error: lookup "), "{error}");
    assert!(error.to_string().ends_with("no such host"), "{error}");
}
