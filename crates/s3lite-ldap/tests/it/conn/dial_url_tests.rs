//! LDAP dialing, TLS, bind and paging through a loopback connection.

use crate::ber::{El, cat as concat, int as enc_int, oct as enc_octets, parse, read_frame, tlv};
use crate::fake::START_TLS_OID;
use s3lite_ldap::pkg::go_ldap::{
    CONTROL_TYPE_PAGING, Conn, DialOpt, ERROR_EMPTY_PASSWORD, LDAP_RESULT_CONNECT_ERROR,
    LDAP_RESULT_INVALID_CREDENTIALS, SCOPE_WHOLE_SUBTREE, SearchRequest, dial_url, get_ldap_error,
    is_error_with_code,
};
use std::sync::Arc;
use std::time::Duration;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use s3lite_testkit::ldap_server::tls::{client_config, roots as root_store, server_config as server_tls_config};

const APPLICATION_BIND_REQUEST: u8 = 0x60;
const APPLICATION_BIND_RESPONSE: u8 = 0x61;
const APPLICATION_SEARCH_REQUEST: u8 = 0x63;
const APPLICATION_SEARCH_RESULT_ENTRY: u8 = 0x64;
const APPLICATION_SEARCH_RESULT_DONE: u8 = 0x65;
const APPLICATION_EXTENDED_REQUEST: u8 = 0x77;
const APPLICATION_EXTENDED_RESPONSE: u8 = 0x78;
const TAG_INTEGER: u8 = 0x02;
const TAG_OCTET_STRING: u8 = 0x04;
const TAG_ENUMERATED: u8 = 0x0a;
const TAG_SEQUENCE: u8 = 0x30;
const TAG_SET: u8 = 0x31;

// Reads one LDAPMessage from the mock-server socket; returns (id, op tag, op contents).
fn srv_read<S: Read>(stream: &mut S) -> Option<(i32, u8, Vec<u8>)> {
    let raw = read_frame(stream).ok()?;
    let (top, _) = parse(&raw)?;
    let k = top.kids();
    Some((k[0].int() as i32, k[1].tag, k[1].content.clone()))
}

fn srv_msg(id: i32, op: Vec<u8>, ctl: Vec<u8>) -> Vec<u8> {
    tlv(TAG_SEQUENCE, &concat(&[enc_int(TAG_INTEGER, id as i64), op, ctl]))
}

fn ldap_result(tag: u8, code: i64, message: &str) -> Vec<u8> {
    tlv(tag, &concat(&[enc_int(TAG_ENUMERATED, code), enc_octets(TAG_OCTET_STRING, b""), enc_octets(TAG_OCTET_STRING, message.as_bytes())]))
}

// serveBind - bind succeeds for cn=admin/secret only.
fn serve_bind(stream: &mut TcpStream, id: i32, content: &[u8]) {
    let k = El { tag: APPLICATION_BIND_REQUEST, content: content.to_vec() }.kids();
    let ok = k[1].text() == "cn=admin" && k[2].content == b"secret";
    let response = if ok { ldap_result(APPLICATION_BIND_RESPONSE, 0, "") } else { ldap_result(APPLICATION_BIND_RESPONSE, 49, "bad creds") };
    stream.write_all(&srv_msg(id, response, vec![])).unwrap();
}

// serveSearch - one entry and the paging cookie of page `page`.
fn serve_search(stream: &mut TcpStream, id: i32, content: &[u8], page: usize) {
    let k = El { tag: APPLICATION_SEARCH_REQUEST, content: content.to_vec() }.kids();
    assert_eq!(k[0].text(), "dc=example,dc=org");
    assert_eq!(k[6].tag, 0x87); // (uid=*) presence filter
    let dn = if page == 0 { "uid=a,dc=example,dc=org" } else { "uid=b,dc=example,dc=org" };
    let attribute = tlv(TAG_SEQUENCE, &concat(&[enc_octets(TAG_OCTET_STRING, b"cn"), tlv(TAG_SET, &enc_octets(TAG_OCTET_STRING, b"Name"))]));
    let entry = tlv(APPLICATION_SEARCH_RESULT_ENTRY, &concat(&[enc_octets(TAG_OCTET_STRING, dn.as_bytes()), tlv(TAG_SEQUENCE, &attribute)]));
    stream.write_all(&srv_msg(id, entry, vec![])).unwrap();
    let cookie: &[u8] = if page == 0 { b"next" } else { b"" };
    let pv = tlv(TAG_SEQUENCE, &concat(&[enc_int(TAG_INTEGER, 0), enc_octets(TAG_OCTET_STRING, cookie)]));
    let ctl = tlv(0xa0, &tlv(TAG_SEQUENCE, &concat(&[enc_octets(TAG_OCTET_STRING, CONTROL_TYPE_PAGING.as_bytes()), enc_octets(TAG_OCTET_STRING, &pv)])));
    stream.write_all(&srv_msg(id, ldap_result(APPLICATION_SEARCH_RESULT_DONE, 0, ""), ctl)).unwrap();
}

// A tiny LDAP server: bind succeeds for cn=admin/secret, search returns two entries over two pages.
fn mock_server() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut page = 0;
        while let Some((id, tag, content)) = srv_read(&mut stream) {
            match tag {
                APPLICATION_BIND_REQUEST => serve_bind(&mut stream, id, &content),
                APPLICATION_SEARCH_REQUEST => {
                    serve_search(&mut stream, id, &content, page);
                    page += 1;
                }
                _ => return,
            }
        }
    });
    port
}

#[test]
fn bind_search_paging() {
    let port = mock_server();
    let mut connection = dial_url(&format!("ldap://127.0.0.1:{}", port), vec![DialOpt::Timeout(Duration::from_secs(5))]).unwrap();
    connection.set_timeout(Duration::from_secs(5));
    assert!(get_ldap_error(&connection.bind("cn=admin", "").unwrap_err()).unwrap().result_code == ERROR_EMPTY_PASSWORD);
    let error = connection.bind("cn=admin", "wrong").unwrap_err();
    assert!(is_error_with_code(&error, LDAP_RESULT_INVALID_CREDENTIALS), "{}", error);
    connection.bind("cn=admin", "secret").unwrap();
    let request = SearchRequest {
        base_dn: "dc=example,dc=org".into(),
        scope: SCOPE_WHOLE_SUBTREE,
        filter: "(uid=*)".into(),
        attributes: vec!["cn".to_string()],
        ..Default::default()
    };
    let result = connection.search_with_paging(&request, 1).unwrap();
    assert_eq!(result.entries.len(), 2);
    assert_eq!(result.entries[0].dn, "uid=a,dc=example,dc=org");
    assert_eq!(result.entries[1].attributes.iter().find(|attribute| attribute.name == "cn").and_then(|found| found.values.first().cloned()).unwrap_or_default(), "Name");
    connection.close().unwrap();
    assert!(connection.is_closing());
}

// ---- TLS: ldaps:// and StartTLS against a mock server using the throw-away test CA of the testkit (fixtures/tls, leaf SAN 127.0.0.1 / localhost) ----

// Answers simple binds (password "secret" only) until the peer goes away.
fn serve_binds<S: Read + Write>(stream: &mut S) {
    while let Some((id, tag, content)) = srv_read(stream) {
        if tag != APPLICATION_BIND_REQUEST {
            return;
        }
        let k = El { tag, content }.kids();
        let response = if k[2].content == b"secret" { ldap_result(APPLICATION_BIND_RESPONSE, 0, "") } else { ldap_result(APPLICATION_BIND_RESPONSE, 49, "bad creds") };
        if stream.write_all(&srv_msg(id, response, vec![])).is_err() {
            return;
        }
    }
}

// implicit = ldaps (TLS from the first byte), otherwise StartTLS is expected first.
fn tls_server(config: Arc<rustls::ServerConfig>, implicit: bool) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let (mut tcp, _) = listener.accept().unwrap();
        if !implicit {
            let (id, tag, content) = srv_read(&mut tcp).unwrap();
            assert_eq!(tag, APPLICATION_EXTENDED_REQUEST);
            let k = El { tag, content }.kids();
            assert_eq!(k[0].text(), START_TLS_OID);
            tcp.write_all(&srv_msg(id, ldap_result(APPLICATION_EXTENDED_RESPONSE, 0, ""), vec![])).unwrap();
        }
        let mut tls = rustls::StreamOwned::new(rustls::ServerConnection::new(config).unwrap(), tcp);
        serve_binds(&mut tls);
    });
    port
}

#[test]
fn ldaps_with_certificate_verification() {
    let (config, roots) = (server_tls_config(), root_store());
    let port = tls_server(config, true);
    let client = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let mut connection = dial_url(&format!("ldaps://localhost:{}", port), vec![DialOpt::TLSConfig(Arc::new(client)), DialOpt::Timeout(Duration::from_secs(5))]).unwrap();
    connection.set_timeout(Duration::from_secs(5));
    connection.bind("cn=admin", "secret").unwrap();
    assert!(is_error_with_code(&connection.bind("cn=admin", "nope").unwrap_err(), LDAP_RESULT_INVALID_CREDENTIALS));
}

#[test]
fn ldaps_rejects_untrusted_certificate() {
    let config = server_tls_config();
    let port = tls_server(config, true);
    // an empty trust store: the handshake must fail unless InsecureSkipVerify is set
    let client = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(rustls::RootCertStore::empty())
        .with_no_client_auth();
    assert!(dial_url(&format!("ldaps://127.0.0.1:{}", port), vec![DialOpt::TLSConfig(Arc::new(client))]).is_err());
}

#[test]
fn start_tls_insecure_skip_verify() {
    let config = server_tls_config();
    let port = tls_server(config, false);
    let mut connection = dial_url(&format!("ldap://127.0.0.1:{}", port), vec![DialOpt::InsecureSkipVerify(true), DialOpt::Timeout(Duration::from_secs(5))]).unwrap();
    connection.set_timeout(Duration::from_secs(5));
    // the config handed to StartTLS is ignored when the dial asked to skip verification (like Config.Connect does)
    let unused = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(rustls::RootCertStore::empty())
        .with_no_client_auth();
    connection.start_tls(Arc::new(unused)).unwrap();
    connection.bind("cn=admin", "secret").unwrap();
    let error = connection.start_tls(client_config()).unwrap_err();
    assert!(error.to_string().contains("ldap: already encrypted"), "{error}");
}

#[test]
fn connect_any_reports_the_last_failure() {
    let dead = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap(); // the listener is gone
    let timeout = DialOpt::Timeout(Duration::from_secs(2));
    let error = dial_url(&format!("ldap://{dead}"), vec![timeout.clone()]).unwrap_err();
    assert!(is_error_with_code(&error, LDAP_RESULT_CONNECT_ERROR), "{}", error);
    let live = TcpListener::bind("127.0.0.1:0").unwrap();
    let ok = live.local_addr().unwrap();
    assert!(dial_url(&format!("ldap://localhost:{}", ok.port()), vec![timeout]).is_ok());
}

#[test]
fn take_plain_only_accepts_a_plain_stream() {
    let closed = Conn::default().start_tls(client_config()).unwrap_err();
    assert_eq!(get_ldap_error(&closed).unwrap().err.as_deref(), Some("ldap: connection closed"));
    let options = || vec![DialOpt::InsecureSkipVerify(true), DialOpt::Timeout(Duration::from_secs(5))];
    let port = tls_server(server_tls_config(), true);
    let mut connection = dial_url(&format!("ldaps://127.0.0.1:{port}"), options()).unwrap();
    let error = connection.start_tls(client_config()).unwrap_err();
    assert_eq!(get_ldap_error(&error).unwrap().err.as_deref(), Some("ldap: already encrypted"));

    let port = tls_server(server_tls_config(), false);
    let mut connection = dial_url(&format!("ldap://127.0.0.1:{port}"), options()).unwrap();
    connection.set_timeout(Duration::from_secs(5));
    connection.start_tls(client_config()).unwrap();
}
