//! `pkg::certs` (CertPool, GetRootCAs, the hot-reloading certificate Manager) and TLS serving: an HTTPS server on
//! 127.0.0.1 whose certificates come from the manager, with clients built by `NewClientConfig`.
use rustls::pki_types::{pem::PemObject as _, CertificateDer};
use crate::common::{parse_reply, reply};
use s3lite_config::internal::config::LoadX509KeyPair;
use s3lite_ctx::Ctx;
use s3lite_tlskit::ServerTlsConfig;
use s3lite_gostd::vendor::net_http as nh;
use s3lite_http::internal::http::{self as xhttp, NewClientConfig, TlsConfig};
use s3lite_http::pkg::certs::{self, ClientHelloInfo, Manager};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const CA1: &[u8] = include_bytes!("../fixtures/go_tls/ca1.pem");
const VALID_CRT: &[u8] = include_bytes!("../fixtures/go_tls/valid.crt");
const VALID_KEY: &[u8] = include_bytes!("../fixtures/go_tls/valid.key");
const SAN_CRT: &[u8] = include_bytes!("../fixtures/go_tls/san.crt");
const SAN_KEY: &[u8] = include_bytes!("../fixtures/go_tls/san.key");

/// A scratch directory removed on drop.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Dir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!("s3lite-http-it-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        std::fs::create_dir_all(&p).unwrap();
        Dir(p)
    }
    fn put(&self, name: &str, data: &[u8]) -> String {
        let p = self.0.join(name);
        std::fs::write(&p, data).unwrap();
        p.to_string_lossy().into_owned()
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
    CertificateDer::pem_slice_iter(&pem).next().unwrap().unwrap().to_vec()
}

fn hello(sni: &str) -> ClientHelloInfo {
    ClientHelloInfo { ServerName: sni.into(), LocalAddr: String::new() }
}

fn manager(dir: &Dir) -> Manager {
    let (c, k) = (dir.put("a.crt", VALID_CRT), dir.put("a.key", VALID_KEY));
    certs::NewManager(&Ctx::background(), &c, &k, LoadX509KeyPair).unwrap()
}

fn leaf(m: &Manager, sni: &str) -> Vec<u8> {
    let got = (m.GetCertificate())(&hello(sni)).unwrap();
    got.Certificate[0].as_ref().to_vec()
}

#[test]
fn a_cert_pool_takes_pem_blocks_and_ignores_junk() {
    let mut pool = certs::NewCertPool();
    assert_eq!(pool.Len(), 0);
    assert!(!pool.AppendCertsFromPEM(b"not a pem"));
    assert!(pool.AppendCertsFromPEM(CA1));
    assert_eq!(pool.Len(), 1);
    assert_eq!(pool.0[0], pem_der(CA1));
    let mut other = certs::NewCertPool();
    other.AppendCertsFromPEM(CA1);
    assert!(pool.Equal(&other));
    other.AddCert(vec![1u8, 2, 3]);
    assert!(!pool.Equal(&other));
    assert_eq!(pool.to_root_cert_store().roots.len(), 1);
}

#[test]
fn root_cas_from_a_file_a_directory_or_nothing() {
    let dir = Dir::new();
    let ca = pem_der(CA1);

    assert!(!certs::GetRootCAs(&dir.0.join("missing").to_string_lossy()).unwrap().0.contains(&ca));

    let file = dir.put("ca.pem", CA1);
    assert!(certs::GetRootCAs(&file).unwrap().0.contains(&ca));

    let bundle = Dir::new();
    bundle.put("one.pem", CA1);
    bundle.put("junk.txt", b"hello");
    std::fs::create_dir(bundle.0.join("sub")).unwrap();
    assert!(certs::GetRootCAs(&bundle.path()).unwrap().0.contains(&ca), "unreadable or non-PEM entries are skipped");
}

#[test]
fn a_file_without_any_certificate_is_an_error() {
    let dir = Dir::new();
    let junk = dir.put("junk.pem", b"-----BEGIN NOTHING-----\nAAAA\n-----END NOTHING-----\n");
    let e = certs::GetRootCAs(&junk).unwrap_err();
    assert!(e.to_string().contains("does not contain a valid X.509 PEM-encoded certificate"), "{e}");
}

#[tokio::test]
async fn the_manager_serves_its_first_certificate_and_a_missing_file_is_an_error() {
    let dir = Dir::new();
    let m = manager(&dir);
    assert_eq!(leaf(&m, ""), pem_der(VALID_CRT));
    assert_eq!(leaf(&m, "anything"), pem_der(VALID_CRT), "one certificate answers every name");
    let none = certs::NewManager(&Ctx::background(), "/no/such.crt", "/no/such.key", LoadX509KeyPair);
    assert!(none.is_err());
}

#[tokio::test]
async fn with_several_certificates_the_server_name_picks_one_and_unknown_names_get_the_first() {
    let dir = Dir::new();
    let m = manager(&dir);
    m.AddCertificate(&dir.put("b.crt", SAN_CRT), &dir.put("b.key", SAN_KEY)).unwrap();
    assert_eq!(leaf(&m, "other.example"), pem_der(SAN_CRT));
    assert_eq!(leaf(&m, "node2"), pem_der(VALID_CRT));
    assert_eq!(leaf(&m, "unknown.example"), pem_der(VALID_CRT));
    assert_eq!(leaf(&m, ""), pem_der(VALID_CRT));
    let by_ip = ClientHelloInfo { ServerName: String::new(), LocalAddr: "other.example".into() };
    assert_eq!((m.GetCertificate())(&by_ip).unwrap().Certificate[0].as_ref(), &pem_der(SAN_CRT)[..], "without SNI the local address is matched");
}

#[tokio::test]
async fn reload_picks_up_a_replaced_certificate_and_keeps_the_old_one_when_the_new_one_is_broken() {
    let dir = Dir::new();
    let m = manager(&dir);
    assert_eq!(leaf(&m, ""), pem_der(VALID_CRT));

    dir.put("a.crt", SAN_CRT);
    dir.put("a.key", SAN_KEY);
    m.Reload().unwrap();
    assert_eq!(leaf(&m, ""), pem_der(SAN_CRT));
    assert_eq!(m.GetClientCertificate().unwrap().Certificate[0].as_ref(), &pem_der(SAN_CRT)[..]);

    dir.put("a.key", b"broken");
    assert!(m.Reload().is_err());
    assert_eq!(leaf(&m, ""), pem_der(SAN_CRT), "a failed reload must not drop the certificate in use");
}

#[tokio::test]
async fn the_manager_reloads_by_itself_at_the_configured_interval() {
    let dir = Dir::new();
    let m = manager(&dir);
    m.UpdateReloadDuration(Duration::from_millis(100));
    dir.put("a.crt", SAN_CRT);
    dir.put("a.key", SAN_KEY);
    let until = Instant::now() + Duration::from_secs(10);
    while leaf(&m, "") != pem_der(SAN_CRT) {
        assert!(Instant::now() < until, "the periodic reload never happened");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test]
async fn cancelling_the_context_stops_the_periodic_reload() {
    let dir = Dir::new();
    let (c, k) = (dir.put("a.crt", VALID_CRT), dir.put("a.key", VALID_KEY));
    let ctx = Ctx::background().child();
    let m = certs::NewManager(&ctx, &c, &k, LoadX509KeyPair).unwrap();
    m.UpdateReloadDuration(Duration::from_millis(100));
    ctx.cancel();
    tokio::time::sleep(Duration::from_millis(700)).await;
    dir.put("a.crt", SAN_CRT);
    dir.put("a.key", SAN_KEY);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(leaf(&m, ""), pem_der(VALID_CRT), "reloaded after the context was cancelled");
}

#[test]
fn a_single_certificate_loads_through_any_loader_and_reloads_on_demand() {
    let dir = Dir::new();
    let (c, k) = (dir.put("x.crt", b"v1"), dir.put("x.key", b"k"));
    let loads = Arc::new(AtomicUsize::new(0));
    let l = loads.clone();
    let cert = certs::NewCertificate(&c, &k, move |cf: &str, _k: &str| {
        l.fetch_add(1, Ordering::SeqCst);
        Ok(std::fs::read_to_string(cf)?)
    })
    .unwrap();
    assert_eq!(cert.Get(), "v1");
    std::fs::write(&c, b"v2").unwrap();
    assert_eq!(cert.Get(), "v1", "nothing changes until a reload");
    cert.Reload().unwrap();
    assert_eq!(cert.Get(), "v2");
    assert_eq!(*cert.GetArc(), "v2");
    assert_eq!(loads.load(Ordering::SeqCst), 2);
}

// ---------------------------------------------------------------------------------------------------------------
// HTTPS serving with the manager's certificates
// ---------------------------------------------------------------------------------------------------------------

fn client_config(h2: bool) -> Arc<rustls::ClientConfig> {
    let mut roots = rustls::RootCertStore::empty();
    for c in CertificateDer::pem_slice_iter(&CA1) {
        roots.add(c.unwrap()).unwrap();
    }
    Arc::new(NewClientConfig(&TlsConfig { RootCAs: Some(roots), ..Default::default() }, h2).unwrap())
}

/// An HTTPS server on 127.0.0.1:<ephemeral> whose certificates come from `m`; every request is answered by `h`.
pub async fn start_https(m: &Manager, h: nh::Handler) -> std::net::SocketAddr {
    let mut srv = xhttp::NewServer(vec!["127.0.0.1:0".to_string()]);
    srv.UseHandler(h).UseTLSConfig(Some(ServerTlsConfig {
        get_certificate: Some(m.GetCertificate()),
        alpn_protocols: vec!["http/1.1".to_string()],
        ..Default::default()
    }));
    let srv = Arc::new(srv);
    let run = srv.Init(&Ctx::background(), |a: &str, e: &anyhow::Error| panic!("listen {a}: {e}")).await.unwrap();
    let addr = srv.listener.lock().as_ref().unwrap().Addrs()[0];
    tokio::spawn(async move {
        let _keep = srv.clone();
        let _ = run().await;
    });
    addr
}

pub fn ok_handler(body: &'static str) -> nh::Handler {
    nh::HandlerFunc::new(move |mut w: nh::ResponseWriterHandle, _r: nh::Request| async move {
        reply(&mut w, 200, body);
    })
}

async fn https_get(addr: std::net::SocketAddr, host: &str) -> anyhow::Result<crate::common::Reply> {
    let tcp = tokio::net::TcpStream::connect(addr).await?;
    let name = rustls::pki_types::ServerName::try_from(host.to_string())?;
    let mut s = tokio_rustls::TlsConnector::from(client_config(false)).connect(name, tcp).await?;
    s.write_all(format!("GET / HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n").as_bytes()).await?;
    let mut out = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(5), s.read_to_end(&mut out)).await;
    Ok(parse_reply(&out))
}

#[tokio::test]
async fn https_is_served_with_the_certificate_the_manager_selects() {
    let dir = Dir::new();
    let m = manager(&dir);
    m.AddCertificate(&dir.put("b.crt", SAN_CRT), &dir.put("b.key", SAN_KEY)).unwrap();
    let h = nh::HandlerFunc::new(|mut w: nh::ResponseWriterHandle, r: nh::Request| async move {
        reply(&mut w, 200, &format!("tls={}", r.TLS.is_some()));
    });
    let addr = start_https(&m, h).await;

    let r = https_get(addr, "node2").await.unwrap();
    assert_eq!((r.status, r.text().as_str()), (200, "tls=true"));
    let r = https_get(addr, "other.example").await.unwrap();
    assert_eq!((r.status, r.text().as_str()), (200, "tls=true"));
}

#[tokio::test]
async fn a_certificate_replaced_on_disk_is_served_to_new_connections_after_reload() {
    let dir = Dir::new();
    let m = manager(&dir);
    let addr = start_https(&m, ok_handler("ok")).await;

    assert!(https_get(addr, "node2").await.is_ok());
    assert!(https_get(addr, "other.example").await.is_err(), "the first certificate does not cover other.example");
    dir.put("a.crt", SAN_CRT);
    dir.put("a.key", SAN_KEY);
    m.Reload().unwrap();
    assert!(https_get(addr, "other.example").await.is_ok());
    assert!(https_get(addr, "node2").await.is_err(), "the replaced certificate no longer covers node2");
}

#[tokio::test]
async fn a_client_that_trusts_another_ca_cannot_connect() {
    let dir = Dir::new();
    let m = manager(&dir);
    let addr = start_https(&m, ok_handler("ok")).await;
    let cfg = Arc::new(NewClientConfig(&TlsConfig { RootCAs: Some(rustls::RootCertStore::empty()), ..Default::default() }, false).unwrap());
    let tcp = tokio::net::TcpStream::connect(addr).await.unwrap();
    let name = rustls::pki_types::ServerName::try_from("node2".to_string()).unwrap();
    assert!(tokio_rustls::TlsConnector::from(cfg).connect(name, tcp).await.is_err());
}

#[test]
fn client_configs_advertise_h2_only_when_asked() {
    let plain = NewClientConfig(&TlsConfig { RootCAs: Some(rustls::RootCertStore::empty()), ..Default::default() }, false).unwrap();
    assert_eq!(plain.alpn_protocols, vec![b"http/1.1".to_vec()]);
    let h2 = NewClientConfig(&TlsConfig { RootCAs: Some(rustls::RootCertStore::empty()), ..Default::default() }, true).unwrap();
    assert_eq!(h2.alpn_protocols, vec![b"h2".to_vec(), b"http/1.1".to_vec()]);
}

#[test]
fn a_server_config_needs_a_certificate_source() {
    let e = xhttp::serverTls::new(&ServerTlsConfig::default()).err().expect("must fail");
    assert!(e.to_string().contains("neither certificate nor get_certificate"), "{e}");
}
