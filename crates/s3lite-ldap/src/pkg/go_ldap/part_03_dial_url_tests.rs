// Unit tests of the network client (child module of part_03_dial_url.rs: they reach its private items).
use rustls::pki_types::{pem::PemObject as _, CertificateDer, PrivateKeyDer};
use super::*;
use std::net::TcpListener;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|x| format!("{:02x}", x)).collect()
}

#[test]
fn filter_compile() {
    // (cn=foo) -> equalityMatch(cn, foo)
    assert_eq!(hex(&compile_filter("(cn=foo)").unwrap()), "a3090402636e0403666f6f");
    // (uid=*) -> present
    assert_eq!(hex(&compile_filter("(uid=*)").unwrap()), "8703756964");
    // (&(a=b)(!(c=d)))
    let f = compile_filter("(&(a=b)(!(c=d)))").unwrap();
    assert_eq!(f[0], 0xa0);
    // substrings, extensible, escapes
    assert_eq!(compile_filter("(cn=a*b*c)").unwrap()[0], 0xa4);
    assert_eq!(compile_filter("(member:1.2.840.113556.1.4.1941:=cn=x)").unwrap()[0], 0xa9);
    assert_eq!(hex(&compile_filter("(a=\\28x\\29)").unwrap()), "a3080401610403287829");
    assert!(compile_filter("cn=foo").is_err());
    assert!(compile_filter("(cn=foo").is_err());
    assert!(compile_filter("(cn=fo\\zz)").is_err());
}

#[test]
fn url_split() {
    assert_eq!(split_url("ldap://h").unwrap(), ("ldap".to_string(), "h".to_string(), 389));
    assert_eq!(split_url("ldaps://h:1636").unwrap(), ("ldaps".to_string(), "h".to_string(), 1636));
    assert_eq!(split_url("ldap://[::1]:3890").unwrap().2, 3890);
    assert!(split_url("http://h").is_err());
    assert!(split_url("h:389").is_err());
}

// Reads one LDAPMessage from the mock-server socket; returns (id, op tag, op contents).
fn srv_read<S: Read>(s: &mut S) -> Option<(i32, u8, Vec<u8>)> {
    let mut h = [0u8; 2];
    s.read_exact(&mut h).ok()?;
    let mut raw = h.to_vec();
    let len = if h[1] & 0x80 == 0 {
        h[1] as usize
    } else {
        let n = (h[1] & 0x7f) as usize;
        let mut b = vec![0u8; n];
        s.read_exact(&mut b).ok()?;
        raw.extend_from_slice(&b);
        b.iter().fold(0usize, |a, x| (a << 8) | *x as usize)
    };
    let hl = raw.len();
    raw.resize(hl + len, 0);
    s.read_exact(&mut raw[hl..]).ok()?;
    let (top, _) = decode_elem(&raw).ok()?;
    let k = top.children().ok()?;
    Some((k[0].int().ok()? as i32, k[1].tag, k[1].content.to_vec()))
}

fn srv_msg(id: i32, op: Vec<u8>, ctl: Vec<u8>) -> Vec<u8> {
    tlv(TAG_SEQUENCE, &concat(&[enc_int(TAG_INTEGER, id as i64), op, ctl]))
}

fn ldap_result(tag: u8, code: i64, message: &str) -> Vec<u8> {
    tlv(tag, &concat(&[enc_int(TAG_ENUMERATED, code), enc_octets(TAG_OCTET_STRING, b""), enc_octets(TAG_OCTET_STRING, message.as_bytes())]))
}

// serveBind - bind succeeds for cn=admin/secret only.
fn serve_bind(s: &mut TcpStream, id: i32, content: &[u8]) {
    let k = (Elem { tag: APPLICATION_BIND_REQUEST, content }).children().unwrap();
    let ok = k[1].string() == "cn=admin" && k[2].content == b"secret";
    let response = if ok { ldap_result(APPLICATION_BIND_RESPONSE, 0, "") } else { ldap_result(APPLICATION_BIND_RESPONSE, 49, "bad creds") };
    s.write_all(&srv_msg(id, response, vec![])).unwrap();
}

// serveSearch - one entry and the paging cookie of page `page`.
fn serve_search(s: &mut TcpStream, id: i32, content: &[u8], page: usize) {
    let k = (Elem { tag: APPLICATION_SEARCH_REQUEST, content }).children().unwrap();
    assert_eq!(k[0].string(), "dc=example,dc=org");
    assert_eq!(k[6].tag, 0x87); // (uid=*) presence filter
    let dn = if page == 0 { "uid=a,dc=example,dc=org" } else { "uid=b,dc=example,dc=org" };
    let attribute = tlv(TAG_SEQUENCE, &concat(&[enc_octets(TAG_OCTET_STRING, b"cn"), tlv(TAG_SET, &enc_octets(TAG_OCTET_STRING, b"Name"))]));
    let entry = tlv(APPLICATION_SEARCH_RESULT_ENTRY, &concat(&[enc_octets(TAG_OCTET_STRING, dn.as_bytes()), tlv(TAG_SEQUENCE, &attribute)]));
    s.write_all(&srv_msg(id, entry, vec![])).unwrap();
    let cookie: &[u8] = if page == 0 { b"next" } else { b"" };
    let pv = tlv(TAG_SEQUENCE, &concat(&[enc_int(TAG_INTEGER, 0), enc_octets(TAG_OCTET_STRING, cookie)]));
    let ctl = tlv(0xa0, &tlv(TAG_SEQUENCE, &concat(&[enc_octets(TAG_OCTET_STRING, CONTROL_TYPE_PAGING.as_bytes()), enc_octets(TAG_OCTET_STRING, &pv)])));
    s.write_all(&srv_msg(id, ldap_result(APPLICATION_SEARCH_RESULT_DONE, 0, ""), ctl)).unwrap();
}

// A tiny LDAP server: bind succeeds for cn=admin/secret, search returns two entries over two pages.
fn mock_server() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        let mut page = 0;
        while let Some((id, tag, content)) = srv_read(&mut s) {
            match tag {
                APPLICATION_BIND_REQUEST => serve_bind(&mut s, id, &content),
                APPLICATION_SEARCH_REQUEST => {
                    serve_search(&mut s, id, &content, page);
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
    let mut c = dial_url(&format!("ldap://127.0.0.1:{}", port), vec![DialOpt::Timeout(Duration::from_secs(5))]).unwrap();
    c.set_timeout(Duration::from_secs(5));
    assert!(get_ldap_error(&c.bind("cn=admin", "").unwrap_err()).unwrap().result_code == ERROR_EMPTY_PASSWORD);
    let e = c.bind("cn=admin", "wrong").unwrap_err();
    assert!(is_error_with_code(&e, LDAP_RESULT_INVALID_CREDENTIALS), "{}", e);
    c.bind("cn=admin", "secret").unwrap();
    let request = SearchRequest {
        base_dn: "dc=example,dc=org".into(),
        scope: SCOPE_WHOLE_SUBTREE,
        filter: "(uid=*)".into(),
        attributes: vec!["cn".to_string()],
        ..Default::default()
    };
    let r = c.search_with_paging(&request, 1).unwrap();
    assert_eq!(r.entries.len(), 2);
    assert_eq!(r.entries[0].dn, "uid=a,dc=example,dc=org");
    assert_eq!(r.entries[1].get_attribute_value("cn"), "Name");
    c.close().unwrap();
    assert!(c.is_closing());
}

// ---- TLS: ldaps:// and StartTLS against a mock server using the throw-away test CA of tests/fixtures/tls (leaf SAN 127.0.0.1 / localhost) ----

const CERT_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/tls/");

fn server_tls_config() -> Arc<rustls::ServerConfig> {
    let cert = std::fs::read(format!("{}leaf.crt", CERT_DIR)).unwrap();
    let key = std::fs::read(format!("{}leaf.p8", CERT_DIR)).unwrap();
    let certs = CertificateDer::pem_slice_iter(&cert).collect::<std::result::Result<Vec<_>, _>>().unwrap();
    let key = PrivateKeyDer::from_pem_slice(&key).unwrap();
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .unwrap();
    Arc::new(config)
}

fn root_store() -> rustls::RootCertStore {
    let ca = std::fs::read(format!("{}ca.crt", CERT_DIR)).unwrap();
    let mut roots = rustls::RootCertStore::empty();
    for c in CertificateDer::pem_slice_iter(&ca) {
        roots.add(c.unwrap()).unwrap();
    }
    roots
}

// Answers simple binds (password "secret" only) until the peer goes away.
fn serve_binds<S: Read + Write>(s: &mut S) {
    while let Some((id, tag, content)) = srv_read(s) {
        if tag != APPLICATION_BIND_REQUEST {
            return;
        }
        let k = (Elem { tag, content: &content }).children().unwrap();
        let response = if k[2].content == b"secret" { ldap_result(APPLICATION_BIND_RESPONSE, 0, "") } else { ldap_result(APPLICATION_BIND_RESPONSE, 49, "bad creds") };
        if s.write_all(&srv_msg(id, response, vec![])).is_err() {
            return;
        }
    }
}

// implicit = ldaps (TLS from the first byte), otherwise StartTLS is expected first.
fn tls_server(config: Arc<rustls::ServerConfig>, implicit: bool) -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let (mut tcp, _) = l.accept().unwrap();
        if !implicit {
            let (id, tag, content) = srv_read(&mut tcp).unwrap();
            assert_eq!(tag, APPLICATION_EXTENDED_REQUEST);
            let k = (Elem { tag, content: &content }).children().unwrap();
            assert_eq!(k[0].string(), START_TLSOID);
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
    let mut c = dial_url(&format!("ldaps://localhost:{}", port), vec![DialOpt::TLSConfig(Arc::new(client)), DialOpt::Timeout(Duration::from_secs(5))]).unwrap();
    c.set_timeout(Duration::from_secs(5));
    c.bind("cn=admin", "secret").unwrap();
    assert!(is_error_with_code(&c.bind("cn=admin", "nope").unwrap_err(), LDAP_RESULT_INVALID_CREDENTIALS));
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
    let mut c = dial_url(&format!("ldap://127.0.0.1:{}", port), vec![DialOpt::InsecureSkipVerify(true), DialOpt::Timeout(Duration::from_secs(5))]).unwrap();
    c.set_timeout(Duration::from_secs(5));
    // the config handed to StartTLS is ignored when the dial asked to skip verification (like Config.Connect does)
    let unused = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(rustls::RootCertStore::empty())
        .with_no_client_auth();
    c.start_tls(Arc::new(unused)).unwrap();
    assert!(c.is_tls);
    c.bind("cn=admin", "secret").unwrap();
    assert!(c.start_tls(insecure_tls_config().unwrap()).is_err()); // already encrypted
}

#[test]
fn connect_any_reports_the_last_failure() {
    let e = connect_any(&[], None).unwrap_err();
    assert_eq!(get_ldap_error(&e).unwrap().result_code, LDAP_RESULT_CONNECT_ERROR);
    assert_eq!(get_ldap_error(&e).unwrap().err.as_deref(), Some("no address resolved"));
    let dead = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap(); // the listener is gone
    let e = connect_any(&[dead], Some(Duration::from_secs(2))).unwrap_err();
    assert!(is_error_with_code(&e, LDAP_RESULT_CONNECT_ERROR), "{}", e);
    let live = TcpListener::bind("127.0.0.1:0").unwrap();
    let ok = live.local_addr().unwrap();
    assert!(connect_any(&[dead, ok], None).is_ok(), "the next address is tried");
    assert!(connect_any(&[ok], Some(Duration::from_secs(2))).unwrap().nodelay().unwrap(), "TCP_NODELAY is set");
}

#[test]
fn take_plain_only_accepts_a_plain_stream() {
    assert_eq!(get_ldap_error(&take_plain(None).unwrap_err()).unwrap().err.as_deref(), Some("ldap: connection closed"));
    let port = tls_server(server_tls_config(), true);
    let mut c = dial_url(&format!("ldaps://127.0.0.1:{}", port), vec![DialOpt::InsecureSkipVerify(true), DialOpt::Timeout(Duration::from_secs(5))]).unwrap();
    assert_eq!(get_ldap_error(&take_plain(c.stream.take()).unwrap_err()).unwrap().err.as_deref(), Some("ldap: already encrypted"));
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let tcp = TcpStream::connect(l.local_addr().unwrap()).unwrap();
    assert!(take_plain(Some(ConnStream::Plain(tcp))).is_ok());
}

#[test]
fn tls_wrap_rejects_names_that_are_no_server_names() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let config = Arc::new(
        rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(root_store())
            .with_no_client_auth(),
    );
    let tcp = TcpStream::connect(l.local_addr().unwrap()).unwrap();
    let e = tls_wrap(tcp, "not a name", config).err().unwrap();
    assert!(e.to_string().contains("ldap: invalid TLS server name \"not a name\""), "{}", e);
    // rustls takes a root-dotted name as it is; the TLS name check then runs against the dotted spelling
    assert!(ServerName::try_from("localhost.".to_string()).is_ok());
    assert!(ServerName::try_from("localhost".to_string()).is_ok());
}

#[test]
fn message_ids_wrap_before_they_overflow() {
    let mut c = Conn::default();
    assert_eq!(c.next_id(), 1);
    c.msg_id = i32::MAX - 2;
    assert_eq!(c.next_id(), i32::MAX - 1);
    assert_eq!(c.next_id(), 1, "back to the start, never zero or negative");
    assert_eq!(c.next_id(), 2);
}

#[test]
fn ldap_results_display_code_and_message() {
    let r = LDAPResult { code: 49, matched_dn: "dc=x".into(), message: "bad".into(), referrals: vec![] };
    assert_eq!(r.to_string(), "LDAP Result Code 49 \"Invalid Credentials\": bad");
    let r = LDAPResult { code: 999, matched_dn: String::new(), message: String::new(), referrals: vec![] };
    assert_eq!(r.to_string(), "LDAP Result Code 999 \"\": ");
}
