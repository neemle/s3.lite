// Unit tests of the network client (child module of part_03_dial_url.rs: they reach its private items).
use rustls::pki_types::{pem::PemObject as _, CertificateDer, PrivateKeyDer};
use super::*;
use std::net::TcpListener;

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{:02x}", x)).collect()
}

#[test]
fn filterCompile() {
    // (cn=foo) -> equalityMatch(cn, foo)
    assert_eq!(hex(&CompileFilter("(cn=foo)").unwrap()), "a3090402636e0403666f6f");
    // (uid=*) -> present
    assert_eq!(hex(&CompileFilter("(uid=*)").unwrap()), "8703756964");
    // (&(a=b)(!(c=d)))
    let f = CompileFilter("(&(a=b)(!(c=d)))").unwrap();
    assert_eq!(f[0], 0xa0);
    // substrings, extensible, escapes
    assert_eq!(CompileFilter("(cn=a*b*c)").unwrap()[0], 0xa4);
    assert_eq!(CompileFilter("(member:1.2.840.113556.1.4.1941:=cn=x)").unwrap()[0], 0xa9);
    assert_eq!(hex(&CompileFilter("(a=\\28x\\29)").unwrap()), "a3080401610403287829");
    assert!(CompileFilter("cn=foo").is_err());
    assert!(CompileFilter("(cn=foo").is_err());
    assert!(CompileFilter("(cn=fo\\zz)").is_err());
}

#[test]
fn urlSplit() {
    assert_eq!(splitURL("ldap://h").unwrap(), ("ldap".to_string(), "h".to_string(), 389));
    assert_eq!(splitURL("ldaps://h:1636").unwrap(), ("ldaps".to_string(), "h".to_string(), 1636));
    assert_eq!(splitURL("ldap://[::1]:3890").unwrap().2, 3890);
    assert!(splitURL("http://h").is_err());
    assert!(splitURL("h:389").is_err());
}

// Reads one LDAPMessage from the mock-server socket; returns (id, op tag, op contents).
fn srvRead<S: Read>(s: &mut S) -> Option<(i32, u8, Vec<u8>)> {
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
    let (top, _) = decodeElem(&raw).ok()?;
    let k = top.children().ok()?;
    Some((k[0].int().ok()? as i32, k[1].tag, k[1].content.to_vec()))
}

fn srvMsg(id: i32, op: Vec<u8>, ctl: Vec<u8>) -> Vec<u8> {
    tlv(TAG_SEQUENCE, &concat(&[encInt(TAG_INTEGER, id as i64), op, ctl]))
}

fn ldapResult(tag: u8, code: i64, msg: &str) -> Vec<u8> {
    tlv(tag, &concat(&[encInt(TAG_ENUMERATED, code), encOctets(TAG_OCTET_STRING, b""), encOctets(TAG_OCTET_STRING, msg.as_bytes())]))
}

// serveBind - bind succeeds for cn=admin/secret only.
fn serveBind(s: &mut TcpStream, id: i32, content: &[u8]) {
    let k = (Elem { tag: ApplicationBindRequest, content }).children().unwrap();
    let ok = k[1].string() == "cn=admin" && k[2].content == b"secret";
    let resp = if ok { ldapResult(ApplicationBindResponse, 0, "") } else { ldapResult(ApplicationBindResponse, 49, "bad creds") };
    s.write_all(&srvMsg(id, resp, vec![])).unwrap();
}

// serveSearch - one entry and the paging cookie of page `page`.
fn serveSearch(s: &mut TcpStream, id: i32, content: &[u8], page: usize) {
    let k = (Elem { tag: ApplicationSearchRequest, content }).children().unwrap();
    assert_eq!(k[0].string(), "dc=example,dc=org");
    assert_eq!(k[6].tag, 0x87); // (uid=*) presence filter
    let dn = if page == 0 { "uid=a,dc=example,dc=org" } else { "uid=b,dc=example,dc=org" };
    let attr = tlv(TAG_SEQUENCE, &concat(&[encOctets(TAG_OCTET_STRING, b"cn"), tlv(TAG_SET, &encOctets(TAG_OCTET_STRING, b"Name"))]));
    let entry = tlv(ApplicationSearchResultEntry, &concat(&[encOctets(TAG_OCTET_STRING, dn.as_bytes()), tlv(TAG_SEQUENCE, &attr)]));
    s.write_all(&srvMsg(id, entry, vec![])).unwrap();
    let cookie: &[u8] = if page == 0 { b"next" } else { b"" };
    let pv = tlv(TAG_SEQUENCE, &concat(&[encInt(TAG_INTEGER, 0), encOctets(TAG_OCTET_STRING, cookie)]));
    let ctl = tlv(0xa0, &tlv(TAG_SEQUENCE, &concat(&[encOctets(TAG_OCTET_STRING, ControlTypePaging.as_bytes()), encOctets(TAG_OCTET_STRING, &pv)])));
    s.write_all(&srvMsg(id, ldapResult(ApplicationSearchResultDone, 0, ""), ctl)).unwrap();
}

// A tiny LDAP server: bind succeeds for cn=admin/secret, search returns two entries over two pages.
fn mockServer() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        let mut page = 0;
        while let Some((id, tag, content)) = srvRead(&mut s) {
            match tag {
                ApplicationBindRequest => serveBind(&mut s, id, &content),
                ApplicationSearchRequest => {
                    serveSearch(&mut s, id, &content, page);
                    page += 1;
                }
                _ => return,
            }
        }
    });
    port
}

#[test]
fn bindSearchPaging() {
    let port = mockServer();
    let mut c = DialURL(&format!("ldap://127.0.0.1:{}", port), vec![DialOpt::Timeout(Duration::from_secs(5))]).unwrap();
    c.SetTimeout(Duration::from_secs(5));
    assert!(GetLDAPError(&c.Bind("cn=admin", "").unwrap_err()).unwrap().ResultCode == ErrorEmptyPassword);
    let e = c.Bind("cn=admin", "wrong").unwrap_err();
    assert!(IsErrorWithCode(&e, LDAPResultInvalidCredentials), "{}", e);
    c.Bind("cn=admin", "secret").unwrap();
    let req = SearchRequest {
        BaseDN: "dc=example,dc=org".into(),
        Scope: ScopeWholeSubtree,
        Filter: "(uid=*)".into(),
        Attributes: vec!["cn".to_string()],
        ..Default::default()
    };
    let r = c.SearchWithPaging(&req, 1).unwrap();
    assert_eq!(r.Entries.len(), 2);
    assert_eq!(r.Entries[0].DN, "uid=a,dc=example,dc=org");
    assert_eq!(r.Entries[1].GetAttributeValue("cn"), "Name");
    c.Close().unwrap();
    assert!(c.IsClosing());
}

// ---- TLS: ldaps:// and StartTLS against a mock server using the throw-away test CA of tests/fixtures/tls (leaf SAN 127.0.0.1 / localhost) ----

const certDir: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/tls/");

fn serverTLSConfig() -> Arc<rustls::ServerConfig> {
    let cert = std::fs::read(format!("{}leaf.crt", certDir)).unwrap();
    let key = std::fs::read(format!("{}leaf.p8", certDir)).unwrap();
    let certs = CertificateDer::pem_slice_iter(&cert).collect::<std::result::Result<Vec<_>, _>>().unwrap();
    let key = PrivateKeyDer::from_pem_slice(&key).unwrap();
    let cfg = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .unwrap();
    Arc::new(cfg)
}

fn rootStore() -> rustls::RootCertStore {
    let ca = std::fs::read(format!("{}ca.crt", certDir)).unwrap();
    let mut roots = rustls::RootCertStore::empty();
    for c in CertificateDer::pem_slice_iter(&ca) {
        roots.add(c.unwrap()).unwrap();
    }
    roots
}

// Answers simple binds (password "secret" only) until the peer goes away.
fn serveBinds<S: Read + Write>(s: &mut S) {
    while let Some((id, tag, content)) = srvRead(s) {
        if tag != ApplicationBindRequest {
            return;
        }
        let k = (Elem { tag, content: &content }).children().unwrap();
        let resp = if k[2].content == b"secret" { ldapResult(ApplicationBindResponse, 0, "") } else { ldapResult(ApplicationBindResponse, 49, "bad creds") };
        if s.write_all(&srvMsg(id, resp, vec![])).is_err() {
            return;
        }
    }
}

// implicit = ldaps (TLS from the first byte), otherwise StartTLS is expected first.
fn tlsServer(cfg: Arc<rustls::ServerConfig>, implicit: bool) -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let (mut tcp, _) = l.accept().unwrap();
        if !implicit {
            let (id, tag, content) = srvRead(&mut tcp).unwrap();
            assert_eq!(tag, ApplicationExtendedRequest);
            let k = (Elem { tag, content: &content }).children().unwrap();
            assert_eq!(k[0].string(), StartTLSOID);
            tcp.write_all(&srvMsg(id, ldapResult(ApplicationExtendedResponse, 0, ""), vec![])).unwrap();
        }
        let mut tls = rustls::StreamOwned::new(rustls::ServerConnection::new(cfg).unwrap(), tcp);
        serveBinds(&mut tls);
    });
    port
}

#[test]
fn ldapsWithCertificateVerification() {
    let (cfg, roots) = (serverTLSConfig(), rootStore());
    let port = tlsServer(cfg, true);
    let client = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let mut c = DialURL(&format!("ldaps://localhost:{}", port), vec![DialOpt::TLSConfig(Arc::new(client)), DialOpt::Timeout(Duration::from_secs(5))]).unwrap();
    c.SetTimeout(Duration::from_secs(5));
    c.Bind("cn=admin", "secret").unwrap();
    assert!(IsErrorWithCode(&c.Bind("cn=admin", "nope").unwrap_err(), LDAPResultInvalidCredentials));
}

#[test]
fn ldapsRejectsUntrustedCertificate() {
    let cfg = serverTLSConfig();
    let port = tlsServer(cfg, true);
    // an empty trust store: the handshake must fail unless InsecureSkipVerify is set
    let client = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(rustls::RootCertStore::empty())
        .with_no_client_auth();
    assert!(DialURL(&format!("ldaps://127.0.0.1:{}", port), vec![DialOpt::TLSConfig(Arc::new(client))]).is_err());
}

#[test]
fn startTLSInsecureSkipVerify() {
    let cfg = serverTLSConfig();
    let port = tlsServer(cfg, false);
    let mut c = DialURL(&format!("ldap://127.0.0.1:{}", port), vec![DialOpt::InsecureSkipVerify(true), DialOpt::Timeout(Duration::from_secs(5))]).unwrap();
    c.SetTimeout(Duration::from_secs(5));
    // the config handed to StartTLS is ignored when the dial asked to skip verification (like Config.Connect does)
    let unused = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(rustls::RootCertStore::empty())
        .with_no_client_auth();
    c.StartTLS(Arc::new(unused)).unwrap();
    assert!(c.isTLS);
    c.Bind("cn=admin", "secret").unwrap();
    assert!(c.StartTLS(insecureTLSConfig().unwrap()).is_err()); // already encrypted
}

#[test]
fn connectAnyReportsTheLastFailure() {
    let e = connectAny(&[], None).unwrap_err();
    assert_eq!(GetLDAPError(&e).unwrap().ResultCode, LDAPResultConnectError);
    assert_eq!(GetLDAPError(&e).unwrap().Err.as_deref(), Some("no address resolved"));
    let dead = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap(); // the listener is gone
    let e = connectAny(&[dead], Some(Duration::from_secs(2))).unwrap_err();
    assert!(IsErrorWithCode(&e, LDAPResultConnectError), "{}", e);
    let live = TcpListener::bind("127.0.0.1:0").unwrap();
    let ok = live.local_addr().unwrap();
    assert!(connectAny(&[dead, ok], None).is_ok(), "the next address is tried");
    assert!(connectAny(&[ok], Some(Duration::from_secs(2))).unwrap().nodelay().unwrap(), "TCP_NODELAY is set");
}

#[test]
fn takePlainOnlyAcceptsAPlainStream() {
    assert_eq!(GetLDAPError(&takePlain(None).unwrap_err()).unwrap().Err.as_deref(), Some("ldap: connection closed"));
    let port = tlsServer(serverTLSConfig(), true);
    let mut c = DialURL(&format!("ldaps://127.0.0.1:{}", port), vec![DialOpt::InsecureSkipVerify(true), DialOpt::Timeout(Duration::from_secs(5))]).unwrap();
    assert_eq!(GetLDAPError(&takePlain(c.stream.take()).unwrap_err()).unwrap().Err.as_deref(), Some("ldap: already encrypted"));
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let tcp = TcpStream::connect(l.local_addr().unwrap()).unwrap();
    assert!(takePlain(Some(ConnStream::Plain(tcp))).is_ok());
}

#[test]
fn tlsWrapRejectsNamesThatAreNoServerNames() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let cfg = Arc::new(
        rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(rootStore())
            .with_no_client_auth(),
    );
    let tcp = TcpStream::connect(l.local_addr().unwrap()).unwrap();
    let e = tlsWrap(tcp, "not a name", cfg).err().unwrap();
    assert!(e.to_string().contains("ldap: invalid TLS server name \"not a name\""), "{}", e);
    // rustls takes a root-dotted name as it is; the TLS name check then runs against the dotted spelling
    assert!(ServerName::try_from("localhost.".to_string()).is_ok());
    assert!(ServerName::try_from("localhost".to_string()).is_ok());
}

#[test]
fn messageIdsWrapBeforeTheyOverflow() {
    let mut c = Conn::default();
    assert_eq!(c.nextID(), 1);
    c.msgID = i32::MAX - 2;
    assert_eq!(c.nextID(), i32::MAX - 1);
    assert_eq!(c.nextID(), 1, "back to the start, never zero or negative");
    assert_eq!(c.nextID(), 2);
}

#[test]
fn ldapResultsDisplayCodeAndMessage() {
    let r = LDAPResult { code: 49, matchedDN: "dc=x".into(), message: "bad".into(), referrals: vec![] };
    assert_eq!(r.to_string(), "LDAP Result Code 49 \"Invalid Credentials\": bad");
    let r = LDAPResult { code: 999, matchedDN: String::new(), message: String::new(), referrals: vec![] };
    assert_eq!(r.to_string(), "LDAP Result Code 999 \"\": ");
}
