//! Server set-up that is rarely used (base context, source trust, TCP options, a header limit below the default), connections that
//! end before or while they are told what they speak, a certificate manager that takes a hangup, and certificate sources that
//! fail.
use crate::it_tests::common::{app, get, reply};
use rustls::pki_types::PrivateKeyDer;
use s3lite_ctx::Ctx;
use crate::internal::handlers::SourceTrust;
use crate::internal::http::{self as xhttp, ConnMeta, ServerTls, Surface};
use crate::pkg::certs;
use s3lite_tlskit::{ServerTlsConfig, TlsCertificate};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const VALID_CRT: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/valid.crt"));
const VALID_KEY: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/valid.key"));

type Lines = Arc<parking_lot::Mutex<Vec<String>>>;

/// A server with a logger that keeps its lines.
async fn start_logged(configure: impl FnOnce(&mut xhttp::Server)) -> (Arc<xhttp::Server>, std::net::SocketAddr, Lines) {
    let lines: Lines = Default::default();
    let sink = lines.clone();
    let mut server = xhttp::new_server(vec!["127.0.0.1:0".to_string()]);
    server.use_fallback(app(|_request| async { reply(200, "served") })).use_custom_logger(Arc::new(move |line: &str| sink.lock().push(line.to_string())));
    configure(&mut server);
    let server = Arc::new(server);
    let run = server.initialize(&Ctx::background(), |address: &str, error: &anyhow::Error| panic!("listen {address}: {error}")).await.unwrap();
    let address = server.listener.lock().as_ref().unwrap().addrs()[0];
    tokio::spawn(async move {
        let _ = run().await;
    });
    (server, address, lines)
}

async fn wait_for_a_line(lines: &Lines, containing: &str) {
    let until = Instant::now() + Duration::from_secs(15);
    while !lines.lock().iter().any(|line| line.contains(containing)) {
        assert!(Instant::now() < until, "no log line with {containing:?}: {:?}", lines.lock());
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn a_server_serves_with_its_own_base_context_source_trust_tcp_options_and_a_small_header_limit() {
    let base = Ctx::background();
    let (_server, address, _lines) = start_logged(|server| {
        server.use_base_context(&base).use_source_trust(Arc::new(SourceTrust::default())).use_tcp_options(xhttp::TCPOptions { no_delay: true, ..Default::default() });
        server.http_server.get_mut().max_header_bytes = 1000;
    })
    .await;
    assert_eq!(get(address, "/").await.text(), "served");
}

#[tokio::test]
async fn a_server_with_no_address_to_bind_cannot_be_initialized() {
    let mut server = xhttp::new_server(vec!["192.0.2.1:1".to_string()]);
    server.use_fallback(app(|_request| async { reply(200, "served") }));
    let reported = Arc::new(AtomicUsize::new(0));
    let count = reported.clone();
    let error = server.initialize(&Ctx::background(), move |_address: &str, _error: &anyhow::Error| {
        count.fetch_add(1, Ordering::SeqCst);
    })
    .await
    .err()
    .unwrap();
    assert_eq!(error.to_string(), "no available interface found");
    assert_eq!(reported.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_connection_that_ends_or_breaks_before_it_says_what_it_speaks_is_logged_or_just_closed() {
    let (_server, address, lines) = start_logged(|_| {}).await;
    drop(tokio::net::TcpStream::connect(address).await.unwrap()); // ends with nothing said
    let broken = tokio::net::TcpStream::connect(address).await.unwrap();
    socket2::SockRef::from(&broken).set_linger(Some(Duration::ZERO)).unwrap();
    drop(broken); // reset before anything was said
    // http/2 with prior knowledge that breaks its own framing
    let mut h2c = tokio::net::TcpStream::connect(address).await.unwrap();
    h2c.write_all(b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n").await.unwrap();
    h2c.write_all(&[0xff; 32]).await.unwrap();
    wait_for_a_line(&lines, "http: serve error from 127.0.0.1:").await;
    assert_eq!(get(address, "/").await.text(), "served", "the server goes on");
}

#[tokio::test]
async fn plain_http_on_a_tls_port_is_answered_and_logged() {
    let (_server, address, lines) = start_logged(|server| {
        server.use_tls_config(Some(ServerTlsConfig { certificate: Some(Arc::new(TlsCertificate::from_pem(VALID_CRT, VALID_KEY).unwrap())), ..Default::default() }));
    })
    .await;
    let mut tcp = tokio::net::TcpStream::connect(address).await.unwrap();
    tcp.write_all(b"GET / HTTP/1.1\r\nHost: h\r\n\r\n").await.unwrap();
    let mut out = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(5), tcp.read_to_end(&mut out)).await;
    assert!(String::from_utf8_lossy(&out).contains("Client sent an HTTP request to an HTTPS server"));
    wait_for_a_line(&lines, "does not look like a TLS handshake").await;
}

#[tokio::test]
async fn a_certificate_the_server_cannot_use_ends_the_handshake_and_the_config() {
    let no_key = TlsCertificate { certificate: Vec::new(), private_key: None };
    let bogus_key = TlsCertificate { certificate: Vec::new(), private_key: Some(PrivateKeyDer::Pkcs8(vec![1u8, 2, 3].into())) };
    for certificate in [no_key, bogus_key] {
        let config = ServerTlsConfig { certificate: Some(Arc::new(certificate)), ..Default::default() };
        assert!(ServerTls::new(&config).is_err());
    }
    // a certificate callback that hands out a certificate with a key the provider cannot load fails the handshake of that connection
    let (_server, address, lines) = start_logged(|server| {
        let bogus = Arc::new(TlsCertificate { certificate: Vec::new(), private_key: Some(PrivateKeyDer::Pkcs8(vec![1u8, 2, 3].into())) });
        server.use_tls_config(Some(ServerTlsConfig { get_certificate: Some(Arc::new(move |_hello| Ok(bogus.clone()))), ..Default::default() }));
    })
    .await;
    let config = xhttp::new_client_config(&xhttp::TlsConfig { insecure_skip_verify: true, ..Default::default() }, false).unwrap();
    let tcp = tokio::net::TcpStream::connect(address).await.unwrap();
    let name = rustls::pki_types::ServerName::try_from("node2".to_string()).unwrap();
    assert!(tokio_rustls::TlsConnector::from(Arc::new(config)).connect(name, tcp).await.is_err());
    wait_for_a_line(&lines, "failed to parse private key").await;
}

#[test]
fn a_surface_with_a_claim_function_claims_what_the_function_says_and_a_detached_connection_has_no_peer() {
    let claim: xhttp::ClaimFn = Arc::new(|method, uri, headers| method == http::Method::POST && uri.path() == "/sts" && headers.contains_key("x-sts"));
    let surface = Surface::filtered("sts", &["/"], claim, axum::Router::new());
    let mut headers = http::HeaderMap::new();
    headers.insert("x-sts", "1".parse().unwrap());
    assert!(surface.claims(&http::Method::POST, &"/sts".parse().unwrap(), &headers));
    assert!(!surface.claims(&http::Method::GET, &"/sts".parse().unwrap(), &headers));
    assert!(!surface.claims(&http::Method::POST, &"/other".parse().unwrap(), &headers));
    assert!(ConnMeta::detached().remote.is_empty());
}

struct TempFiles(std::path::PathBuf);

impl TempFiles {
    fn new(tag: &str) -> TempFiles {
        let dir = std::env::temp_dir().join(format!("s3lite-http-gapsmore-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        TempFiles(dir)
    }
    fn put(&self, name: &str, data: &[u8]) -> String {
        let path = self.0.join(name);
        std::fs::write(&path, data).unwrap();
        path.to_string_lossy().into_owned()
    }
}

impl Drop for TempFiles {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn a_second_certificate_that_cannot_be_loaded_is_refused_and_a_hangup_reloads_the_loaded_ones() {
    let files = TempFiles::new("manager");
    let (crt, key) = (files.put("a.crt", VALID_CRT), files.put("a.key", VALID_KEY));
    let loads = Arc::new(AtomicUsize::new(0));
    let counter = loads.clone();
    let manager = certs::new_manager(&Ctx::background(), &crt, &key, move |cert: &str, key: &str| {
        counter.fetch_add(1, Ordering::SeqCst);
        s3lite_config::internal::config::load_x509_key_pair(cert, key)
    })
    .unwrap();
    assert!(manager.add_certificate("/no/such.crt", "/no/such.key").is_err());
    // our own listener keeps the signal from killing the process until the manager has installed its handler
    let _own = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::hangup()).unwrap();
    manager.reload_on_signal(certs::SIGHUP);
    let before = loads.load(Ordering::SeqCst);
    let until = Instant::now() + Duration::from_secs(20);
    while loads.load(Ordering::SeqCst) == before {
        assert!(Instant::now() < until, "the hangup did not reload the certificate");
        unsafe { libc::raise(libc::SIGHUP) };
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[test]
fn root_authorities_of_a_path_that_is_no_directory_or_cannot_be_read_are_an_error() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
    assert!(certs::get_root_c_as(&format!("{file}/below")).is_err(), "a file is no directory");
    let files = TempFiles::new("roots");
    let socket_path = files.put("sock", b"");
    std::fs::remove_file(&socket_path).unwrap();
    let _socket = std::os::unix::net::UnixListener::bind(&socket_path).unwrap();
    assert!(certs::get_root_c_as(&socket_path).is_err(), "a socket cannot be read");
}
