use crate::fake::*;
use crate::ber::{cat, int, oct, seq, tlv};
use crate::{testdir, tls};
use crate::testdir::{ALICE, BASE, PEOPLE, SVC_DN, SVC_PW};
use s3lite_ldap::pkg::go_ldap;
use std::net::TcpListener;
use std::sync::Arc;
use std::time::{Duration, Instant};
use crate::conn::constants::T5;
use crate::conn::controls_are::{assert_protocol_error, attribute, closed_port, code_of, dial, scripted, search_all};

#[test]
fn ldaps_with_a_trusted_certificate() {
    let srv = Server::dir_ldaps(testdir::standard());
    let url = format!("ldaps://127.0.0.1:{}", srv.port);
    let mut value = go_ldap::dial_url(&url, vec![go_ldap::DialOpt::TLSConfig(tls::client_config()), go_ldap::DialOpt::Timeout(T5)]).expect("trusted CA");
    value.set_timeout(T5);
    value.bind(SVC_DN, SVC_PW).unwrap();
    let res = value.search_entries(&search_all(PEOPLE, "(uid=alice)", &["cn"])).unwrap();
    assert_eq!(attribute(&res.entries[0], "cn"), "Alice A");
    let error = value.start_tls(tls::client_config()).unwrap_err();
    assert!(error.to_string().ends_with("ldap: already encrypted"), "{}", error);
    value.close().unwrap();
    std::thread::sleep(Duration::from_millis(200));
    assert!(srv.requests().iter().any(|item| matches!(item.op, Op::Unbind)), "the unbind travels inside the TLS session");

    // DialTLS: same, with the host:port form
    let mut value = go_ldap::dial_tls("tcp", &format!("127.0.0.1:{}", srv.port), tls::client_config()).unwrap();
    value.set_timeout(T5);
    value.bind(SVC_DN, SVC_PW).unwrap();
    let mut value = go_ldap::dial_tls("tcp", &format!("[127.0.0.1]:{}", srv.port), tls::client_config()).unwrap();
    value.bind(SVC_DN, SVC_PW).unwrap();
}

#[test]
fn ldaps_with_an_untrusted_certificate() {
    let srv = Server::dir_ldaps(testdir::standard());
    let url = format!("ldaps://127.0.0.1:{}", srv.port);
    let empty = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(rustls::RootCertStore::empty())
        .with_no_client_auth();
    let error = go_ldap::dial_url(&url, vec![go_ldap::DialOpt::TLSConfig(Arc::new(empty.clone()))]).unwrap_err();
    assert_eq!(code_of(&error), go_ldap::ERROR_NETWORK);
    assert!(error.to_string().contains("TLS handshake failed"), "{}", error);
    // without any TLS option the system trust store decides, and it does not know the test CA
    let error = go_ldap::dial_url(&url, vec![]).unwrap_err();
    assert!(error.to_string().contains("TLS handshake failed"), "{}", error);
    let error = go_ldap::dial_tls("tcp", &format!("127.0.0.1:{}", srv.port), Arc::new(empty)).unwrap_err();
    assert!(error.to_string().contains("TLS handshake failed"), "{}", error);
    // skipping verification works, even when a strict config is also given
    let mut test_dial_url = go_ldap::dial_url(&url, vec![go_ldap::DialOpt::InsecureSkipVerify(true), go_ldap::DialOpt::Timeout(T5)]).unwrap();
    test_dial_url.set_timeout(T5);
    test_dial_url.bind(SVC_DN, SVC_PW).unwrap();
    let mut test_dial_url = go_ldap::dial_url(&url, vec![go_ldap::DialOpt::TLSConfig(tls::client_config()), go_ldap::DialOpt::InsecureSkipVerify(true)]).unwrap();
    test_dial_url.set_timeout(T5);
    test_dial_url.bind(SVC_DN, SVC_PW).unwrap();
}

#[test]
fn dial_tls_rejects_bad_arguments() {
    let error = go_ldap::dial_tls("udp", "127.0.0.1:636", tls::client_config()).unwrap_err();
    assert!(error.to_string().ends_with("ldap: unsupported network \"udp\""), "{}", error);
    let error = go_ldap::dial_tls("tcp", "127.0.0.1:abc", tls::client_config()).unwrap_err();
    assert_eq!(code_of(&error), go_ldap::ERROR_NETWORK);
    let error = go_ldap::dial_tls("tcp", &format!("127.0.0.1:{}", closed_port()), tls::client_config()).unwrap_err();
    assert_eq!(code_of(&error), go_ldap::LDAP_RESULT_CONNECT_ERROR);
    // no port: 636
    match go_ldap::dial_tls("tcp", "127.0.0.1", tls::client_config()) {
        Ok(value) => assert!(!value.is_closing()),
        Err(error) => assert!(go_ldap::is_error_any_of(&error, &[go_ldap::LDAP_RESULT_CONNECT_ERROR, go_ldap::ERROR_NETWORK]), "{}", error),
    }
    // a name that cannot be resolved
    let error = go_ldap::dial_tls("tcp", &format!("{}:636", "h".repeat(300)), tls::client_config()).unwrap_err();
    assert_eq!(code_of(&error), go_ldap::LDAP_RESULT_CONNECT_ERROR);
}

// ------------------------------------------------------------------------------------------------
// StartTLS
// ------------------------------------------------------------------------------------------------

#[test]
fn start_tls_upgrades_the_connection() {
    let srv = Server::dir_starttls(testdir::standard());
    let mut conn = dial(&srv);
    conn.start_tls(tls::client_config()).expect("trusted CA, SAN 127.0.0.1");
    conn.bind(SVC_DN, SVC_PW).unwrap();
    let res = conn.search_entries(&search_all(PEOPLE, "(uid=bob)", &["cn"])).unwrap();
    assert_eq!(attribute(&res.entries[0], "cn"), "Bob B");
    let error = conn.start_tls(tls::client_config()).unwrap_err();
    assert!(error.to_string().ends_with("ldap: already encrypted"), "{}", error);
    conn.close().unwrap();
    std::thread::sleep(Duration::from_millis(200));
    let ops: Vec<String> = srv
        .requests()
        .iter()
        .map(|item| match &item.op {
            Op::Extended { oid } => format!("ext {}", oid),
            Op::Bind { .. } => "bind".into(),
            Op::Search { .. } => "search".into(),
            Op::Unbind => "unbind".into(),
            Op::Other(other) => format!("other {}", other),
        })
        .collect();
    assert_eq!(ops, vec![format!("ext {}", START_TLS_OID), "bind".into(), "search".into(), "unbind".into()]);
}

#[test]
fn start_tls_fails_cleanly() {
    // the server does not support it: the connection stays usable in plain text
    let srv = Server::dir(testdir::standard());
    let mut value = dial(&srv);
    let error = value.start_tls(tls::client_config()).unwrap_err();
    assert_eq!(code_of(&error), 2, "protocol error from the server: {}", error);
    value.bind(SVC_DN, SVC_PW).expect("still plain and usable");

    // the server says yes but the certificate is not trusted
    let srv = Server::dir_starttls(testdir::standard());
    let mut value = dial(&srv);
    let empty = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(rustls::RootCertStore::empty())
        .with_no_client_auth();
    let error = value.start_tls(Arc::new(empty)).unwrap_err();
    assert!(error.to_string().contains("TLS handshake failed"), "{}", error);
    assert!(value.bind(SVC_DN, SVC_PW).is_err(), "the connection is unusable after a failed handshake");

    // a dial that asked to skip verification keeps doing so for StartTLS
    let srv = Server::dir_starttls(testdir::standard());
    let mut value = go_ldap::dial_url(&srv.url(), vec![go_ldap::DialOpt::InsecureSkipVerify(true), go_ldap::DialOpt::Timeout(T5)]).unwrap();
    value.set_timeout(T5);
    let empty = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(rustls::RootCertStore::empty())
        .with_no_client_auth();
    value.start_tls(Arc::new(empty)).expect("the strict config is ignored");
    value.bind(SVC_DN, SVC_PW).unwrap();
}

#[test]
fn start_tls_answered_with_the_wrong_operation() {
    let srv = Server::plain(|item| vec![bind_result(item.id, 0, "")]);
    let error = dial(&srv).start_tls(tls::client_config()).unwrap_err();
    assert_protocol_error(&error, go_ldap::ERROR_UNEXPECTED_RESPONSE, "ldap: unexpected response op 0x61");
}

#[test]
fn ldaps_over_tls12() {
    // the certificate verifier of the "skip verification" mode also checks TLS 1.2 handshake signatures
    let srv = Server::dir_ldaps_tls12(testdir::standard());
    let url = format!("ldaps://127.0.0.1:{}", srv.port);
    let mut test_dial_url = go_ldap::dial_url(&url, vec![go_ldap::DialOpt::InsecureSkipVerify(true), go_ldap::DialOpt::Timeout(T5)]).unwrap();
    test_dial_url.set_timeout(T5);
    test_dial_url.bind(SVC_DN, SVC_PW).unwrap();
    let mut test_dial_url = go_ldap::dial_url(&url, vec![go_ldap::DialOpt::TLSConfig(tls::client_config())]).expect("verified with the test CA");
    test_dial_url.set_timeout(T5);
    test_dial_url.bind(ALICE, "alicepw").unwrap();
}

#[test]
fn a_frame_that_is_cut_inside_its_length_is_an_error() {
    // a sequence that announces a two byte length and delivers one of them
    let srv = scripted(vec![vec![0x30, 0x82, 0x01]]);
    assert!(dial(&srv).bind(SVC_DN, SVC_PW).is_err());
}

#[test]
fn an_address_without_a_port_uses_the_default_port() {
    // nothing listens on the default port of the sandbox: the dial fails after the URL was understood
    let error = go_ldap::dial_url("ldap://127.0.0.1", vec![go_ldap::DialOpt::Timeout(Duration::from_millis(200))]).err();
    assert!(error.is_none_or(|error| code_of(&error) == go_ldap::LDAP_RESULT_CONNECT_ERROR));
}

#[test]
fn start_tls_answered_with_a_malformed_result() {
    // an extended response without the three parts of an LDAPResult
    let srv = Server::plain(|item| vec![Out::Frame(message(item.id, tlv(0x78, &[]), vec![]))]);
    let error = dial(&srv).start_tls(tls::client_config()).unwrap_err();
    assert_protocol_error(&error, go_ldap::ERROR_UNEXPECTED_RESPONSE, "malformed LDAPResult");
}
