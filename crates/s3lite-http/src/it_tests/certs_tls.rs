//! `pkg::certs` (CertPool, GetRootCAs, the hot-reloading certificate Manager) and TLS serving: an HTTPS server on
//! 127.0.0.1 whose certificates come from the manager, with clients built by `NewClientConfig`.
use rustls::pki_types::{pem::PemObject as _, CertificateDer};
use crate::it_tests::common::{app, parse_reply, reply};
use s3lite_config::internal::config::load_x509_key_pair;
use s3lite_ctx::Ctx;
use s3lite_tlskit::ServerTlsConfig;
use crate::internal::http::{self as xhttp, new_client_config, TlsConfig};
use crate::pkg::certs::{self, ClientHelloInfo, Manager};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const CA1: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/ca1.pem"));
const VALID_CRT: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/valid.crt"));
const VALID_KEY: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/valid.key"));
const SAN_CRT: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/san.crt"));
const SAN_KEY: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/san.key"));

/// A scratch directory removed on drop.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Dir {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let test_temp_dir = std::env::temp_dir().join(format!("s3lite-http-it-{}-{}", std::process::id(), COUNTER.fetch_add(1, Ordering::SeqCst)));
        std::fs::create_dir_all(&test_temp_dir).unwrap();
        Dir(test_temp_dir)
    }
    fn put(&self, name: &str, data: &[u8]) -> String {
        let path = self.0.join(name);
        std::fs::write(&path, data).unwrap();
        path.to_string_lossy().into_owned()
    }
    fn path(&self) -> String {
        self.0.to_string_lossy().into_owned()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn pem_der(pem: &[u8]) -> Vec<u8> {
    CertificateDer::pem_slice_iter(pem).next().unwrap().unwrap().to_vec()
}

fn hello(sni: &str) -> ClientHelloInfo {
    ClientHelloInfo { server_name: sni.into(), local_addr: String::new() }
}

fn manager(directory: &Dir) -> Manager {
    let (put, k) = (directory.put("a.crt", VALID_CRT), directory.put("a.key", VALID_KEY));
    certs::new_manager(&Ctx::background(), &put, &k, load_x509_key_pair).unwrap()
}

fn leaf(manager: &Manager, sni: &str) -> Vec<u8> {
    let got = (manager.get_certificate())(&hello(sni)).unwrap();
    got.certificate[0].as_ref().to_vec()
}

#[test]
fn a_cert_pool_takes_pem_blocks_and_ignores_junk() {
    let mut pool = certs::new_cert_pool();
    assert_eq!(pool.length(), 0);
    assert!(!pool.append_certs_from_pem(b"not a pem"));
    assert!(pool.append_certs_from_pem(CA1));
    assert_eq!(pool.length(), 1);
    assert_eq!(pool.0[0], pem_der(CA1));
    let mut other = certs::new_cert_pool();
    other.append_certs_from_pem(CA1);
    assert!(pool.equal(&other));
    other.add_cert(vec![1u8, 2, 3]);
    assert!(!pool.equal(&other));
    assert_eq!(pool.to_root_cert_store().roots.len(), 1);
}

#[test]
fn root_cas_from_a_file_a_directory_or_nothing() {
    let directory = Dir::new();
    let ca = pem_der(CA1);

    assert!(!certs::get_root_c_as(&directory.0.join("missing").to_string_lossy()).unwrap().0.contains(&ca));

    let file = directory.put("ca.pem", CA1);
    assert!(certs::get_root_c_as(&file).unwrap().0.contains(&ca));

    let bundle = Dir::new();
    bundle.put("one.pem", CA1);
    bundle.put("junk.txt", b"hello");
    std::fs::create_dir(bundle.0.join("sub")).unwrap();
    assert!(certs::get_root_c_as(&bundle.path()).unwrap().0.contains(&ca), "unreadable or non-PEM entries are skipped");
}

#[test]
fn a_file_without_any_certificate_is_an_error() {
    let directory = Dir::new();
    let junk = directory.put("junk.pem", b"-----BEGIN NOTHING-----\nAAAA\n-----END NOTHING-----\n");
    let error = certs::get_root_c_as(&junk).unwrap_err();
    assert!(error.to_string().contains("does not contain a valid X.509 PEM-encoded certificate"), "{error}");
}

#[tokio::test]
async fn the_manager_serves_its_first_certificate_and_a_missing_file_is_an_error() {
    let directory = Dir::new();
    let test_manager = manager(&directory);
    assert_eq!(leaf(&test_manager, ""), pem_der(VALID_CRT));
    assert_eq!(leaf(&test_manager, "anything"), pem_der(VALID_CRT), "one certificate answers every name");
    let none = certs::new_manager(&Ctx::background(), "/no/such.crt", "/no/such.key", load_x509_key_pair);
    assert!(none.is_err());
}

#[tokio::test]
async fn with_several_certificates_the_server_name_picks_one_and_unknown_names_get_the_first() {
    let directory = Dir::new();
    let test_manager = manager(&directory);
    test_manager.add_certificate(&directory.put("b.crt", SAN_CRT), &directory.put("b.key", SAN_KEY)).unwrap();
    assert_eq!(leaf(&test_manager, "other.example"), pem_der(SAN_CRT));
    assert_eq!(leaf(&test_manager, "node2"), pem_der(VALID_CRT));
    assert_eq!(leaf(&test_manager, "unknown.example"), pem_der(VALID_CRT));
    assert_eq!(leaf(&test_manager, ""), pem_der(VALID_CRT));
    let by_ip = ClientHelloInfo { server_name: String::new(), local_addr: "other.example".into() };
    assert_eq!((test_manager.get_certificate())(&by_ip).unwrap().certificate[0].as_ref(), &pem_der(SAN_CRT)[..], "without SNI the local address is matched");
}

#[tokio::test]
async fn reload_picks_up_a_replaced_certificate_and_keeps_the_old_one_when_the_new_one_is_broken() {
    let directory = Dir::new();
    let test_manager = manager(&directory);
    assert_eq!(leaf(&test_manager, ""), pem_der(VALID_CRT));

    directory.put("a.crt", SAN_CRT);
    directory.put("a.key", SAN_KEY);
    test_manager.reload().unwrap();
    assert_eq!(leaf(&test_manager, ""), pem_der(SAN_CRT));
    assert_eq!(test_manager.get_client_certificate().unwrap().certificate[0].as_ref(), &pem_der(SAN_CRT)[..]);

    directory.put("a.key", b"broken");
    assert!(test_manager.reload().is_err());
    assert_eq!(leaf(&test_manager, ""), pem_der(SAN_CRT), "a failed reload must not drop the certificate in use");
}

#[tokio::test]
async fn the_manager_reloads_by_itself_at_the_configured_interval() {
    let directory = Dir::new();
    let test_manager = manager(&directory);
    test_manager.update_reload_duration(Duration::from_millis(100));
    directory.put("a.crt", SAN_CRT);
    directory.put("a.key", SAN_KEY);
    let until = Instant::now() + Duration::from_secs(10);
    while leaf(&test_manager, "") != pem_der(SAN_CRT) {
        assert!(Instant::now() < until, "the periodic reload never happened");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test]
async fn cancelling_the_context_stops_the_periodic_reload() {
    let directory = Dir::new();
    let (put, k) = (directory.put("a.crt", VALID_CRT), directory.put("a.key", VALID_KEY));
    let ctx = Ctx::background().child();
    let manager = certs::new_manager(&ctx, &put, &k, load_x509_key_pair).unwrap();
    manager.update_reload_duration(Duration::from_millis(100));
    ctx.cancel();
    tokio::time::sleep(Duration::from_millis(700)).await;
    directory.put("a.crt", SAN_CRT);
    directory.put("a.key", SAN_KEY);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(leaf(&manager, ""), pem_der(VALID_CRT), "reloaded after the context was cancelled");
}

#[test]
fn a_single_certificate_loads_through_any_loader_and_reloads_on_demand() {
    let directory = Dir::new();
    let (put, k) = (directory.put("x.crt", b"v1"), directory.put("x.key", b"k"));
    let loads = Arc::new(AtomicUsize::new(0));
    let test_loads = loads.clone();
    let cert = certs::new_certificate(&put, &k, move |cf: &str, _k: &str| {
        test_loads.fetch_add(1, Ordering::SeqCst);
        Ok(std::fs::read_to_string(cf)?)
    })
    .unwrap();
    assert_eq!(cert.get_value(), "v1");
    std::fs::write(&put, b"v2").unwrap();
    assert_eq!(cert.get_value(), "v1", "nothing changes until a reload");
    cert.reload().unwrap();
    assert_eq!(cert.get_value(), "v2");
    assert_eq!(*cert.get_arc(), "v2");
    assert_eq!(loads.load(Ordering::SeqCst), 2);
}

// ---------------------------------------------------------------------------------------------------------------
// HTTPS serving with the manager's certificates
// ---------------------------------------------------------------------------------------------------------------

fn client_config(h2: bool) -> Arc<rustls::ClientConfig> {
    let mut roots = rustls::RootCertStore::empty();
    for test_pem_slice_iter in CertificateDer::pem_slice_iter(CA1) {
        roots.add(test_pem_slice_iter.unwrap()).unwrap();
    }
    Arc::new(new_client_config(&TlsConfig { root_c_as: Some(roots), ..Default::default() }, h2).unwrap())
}

/// An HTTPS server on 127.0.0.1:<ephemeral> whose certificates come from `m`; every request is answered by `h`.
pub async fn start_https(manager: &Manager, router: axum::Router) -> std::net::SocketAddr {
    let mut server = xhttp::new_server(vec!["127.0.0.1:0".to_string()]);
    server.use_fallback(router).use_tls_config(Some(ServerTlsConfig {
        get_certificate: Some(manager.get_certificate()),
        alpn_protocols: vec!["http/1.1".to_string()],
        ..Default::default()
    }));
    let server = Arc::new(server);
    let run = server.initialize(&Ctx::background(), |listen_address: &str, error: &anyhow::Error| panic!("listen {listen_address}: {error}")).await.unwrap();
    let address = server.listener.lock().as_ref().unwrap().addrs()[0];
    tokio::spawn(async move {
        let _keep = server.clone();
        let _ = run().await;
    });
    address
}

pub fn ok_handler(body: &'static str) -> axum::Router {
    app(move |_req| async move { reply(200, body) })
}

async fn https_get(address: std::net::SocketAddr, host: &str) -> anyhow::Result<crate::it_tests::common::Reply> {
    let tcp = tokio::net::TcpStream::connect(address).await?;
    let name = rustls::pki_types::ServerName::try_from(host.to_string())?;
    let mut test_connect = tokio_rustls::TlsConnector::from(client_config(false)).connect(name, tcp).await?;
    test_connect.write_all(format!("GET / HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n").as_bytes()).await?;
    let mut out = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(5), test_connect.read_to_end(&mut out)).await;
    Ok(parse_reply(&out))
}

#[tokio::test]
async fn https_is_served_with_the_certificate_the_manager_selects() {
    let directory = Dir::new();
    let cert_manager = manager(&directory);
    cert_manager.add_certificate(&directory.put("b.crt", SAN_CRT), &directory.put("b.key", SAN_KEY)).unwrap();
    let router = app(|request| async move {
        let tls = request.extensions().get::<crate::internal::http::ConnMeta>().is_some_and(|cert_manager| cert_manager.tls.is_some());
        reply(200, &format!("tls={tls}"))
    });
    let address = start_https(&cert_manager, router).await;

    let test_https_get = https_get(address, "node2").await.unwrap();
    assert_eq!((test_https_get.status, test_https_get.text().as_str()), (200, "tls=true"));
    let test_https_get = https_get(address, "other.example").await.unwrap();
    assert_eq!((test_https_get.status, test_https_get.text().as_str()), (200, "tls=true"));
}

#[tokio::test]
async fn a_certificate_replaced_on_disk_is_served_to_new_connections_after_reload() {
    let directory = Dir::new();
    let test_manager = manager(&directory);
    let address = start_https(&test_manager, ok_handler("ok")).await;

    assert!(https_get(address, "node2").await.is_ok());
    assert!(https_get(address, "other.example").await.is_err(), "the first certificate does not cover other.example");
    directory.put("a.crt", SAN_CRT);
    directory.put("a.key", SAN_KEY);
    test_manager.reload().unwrap();
    assert!(https_get(address, "other.example").await.is_ok());
    assert!(https_get(address, "node2").await.is_err(), "the replaced certificate no longer covers node2");
}

#[tokio::test]
async fn a_client_that_trusts_another_ca_cannot_connect() {
    let directory = Dir::new();
    let test_manager = manager(&directory);
    let address = start_https(&test_manager, ok_handler("ok")).await;
    let config = Arc::new(new_client_config(&TlsConfig { root_c_as: Some(rustls::RootCertStore::empty()), ..Default::default() }, false).unwrap());
    let tcp = tokio::net::TcpStream::connect(address).await.unwrap();
    let name = rustls::pki_types::ServerName::try_from("node2".to_string()).unwrap();
    assert!(tokio_rustls::TlsConnector::from(config).connect(name, tcp).await.is_err());
}

#[test]
fn client_configs_advertise_h2_only_when_asked() {
    let plain = new_client_config(&TlsConfig { root_c_as: Some(rustls::RootCertStore::empty()), ..Default::default() }, false).unwrap();
    assert_eq!(plain.alpn_protocols, vec![b"http/1.1".to_vec()]);
    let h2 = new_client_config(&TlsConfig { root_c_as: Some(rustls::RootCertStore::empty()), ..Default::default() }, true).unwrap();
    assert_eq!(h2.alpn_protocols, vec![b"h2".to_vec(), b"http/1.1".to_vec()]);
}

#[test]
fn a_server_config_needs_a_certificate_source() {
    let error = xhttp::ServerTls::new(&ServerTlsConfig::default()).err().expect("must fail");
    assert!(error.to_string().contains("neither certificate nor get_certificate"), "{error}");
}
