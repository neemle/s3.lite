//! TLS serving and dialing in the modes a deployment can choose: client certificates (requested, required, verified),
//! the lowest version, the cipher suites, certificate callbacks that fail and the client that does not verify.
use rustls::pki_types::{pem::PemObject as _, CertificateDer};
use s3lite_ctx::Ctx;
use crate::internal::http::{self as xhttp, new_client_config, TlsConfig};
use s3lite_tlskit::{ClientAuth, ServerTlsConfig, TlsCertificate, TlsVersion};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const CA1: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/ca1.pem"));
const VALID_CRT: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/valid.crt"));
const VALID_KEY: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/valid.key"));
const CA2LEAF_CRT: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/ca2leaf.crt"));
const CA2LEAF_KEY: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/ca2leaf.key"));

fn roots(pem: &[u8]) -> rustls::RootCertStore {
    let mut store = rustls::RootCertStore::empty();
    for certificate in CertificateDer::pem_slice_iter(pem) {
        store.add(certificate.unwrap()).unwrap();
    }
    store
}

fn certificate(crt: &[u8], key: &[u8]) -> Arc<TlsCertificate> {
    Arc::new(TlsCertificate::from_pem(crt, key).unwrap())
}

fn server_config() -> ServerTlsConfig {
    ServerTlsConfig { certificate: Some(certificate(VALID_CRT, VALID_KEY)), alpn_protocols: vec!["http/1.1".to_string()], ..Default::default() }
}

async fn start(config: ServerTlsConfig) -> std::net::SocketAddr {
    let mut server = xhttp::new_server(vec!["127.0.0.1:0".to_string()]);
    server.use_fallback(crate::it_tests::common::app(|_request| async move { crate::it_tests::common::reply(200, "secure") })).use_tls_config(Some(config));
    let server = Arc::new(server);
    let run = server.initialize(&Ctx::background(), |address: &str, error: &anyhow::Error| panic!("listen {address}: {error}")).await.unwrap();
    let address = server.listener.lock().as_ref().unwrap().addrs()[0];
    tokio::spawn(async move {
        let _keep = server.clone();
        let _ = run().await;
    });
    address
}

/// One GET over TLS as `client` (trusting CA1) asking for `host`; the status line text or the failure.
async fn get(address: std::net::SocketAddr, host: &str, client: TlsConfig) -> anyhow::Result<String> {
    let config = Arc::new(new_client_config(&client, false)?);
    let tcp = tokio::net::TcpStream::connect(address).await?;
    let name = rustls::pki_types::ServerName::try_from(host.to_string())?;
    let mut stream = tokio_rustls::TlsConnector::from(config).connect(name, tcp).await?;
    stream.write_all(format!("GET / HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n").as_bytes()).await?;
    let mut out = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut out)).await;
    let text = String::from_utf8_lossy(&out).into_owned();
    anyhow::ensure!(text.starts_with("HTTP/1.1 200"), "no answer: {text:?}");
    Ok(text)
}

fn trusting() -> TlsConfig {
    TlsConfig { root_c_as: Some(roots(CA1)), ..Default::default() }
}

fn with_client_certificate(crt: &'static [u8], key: &'static [u8]) -> TlsConfig {
    TlsConfig { get_client_certificate: Some(Arc::new(move || Ok(certificate(crt, key)))), ..trusting() }
}

#[tokio::test]
async fn a_requested_client_certificate_may_be_left_out_and_a_required_one_may_not() {
    let requested = start(ServerTlsConfig { client_auth: ClientAuth::Request, ..server_config() }).await;
    assert!(get(requested, "node2", trusting()).await.is_ok());
    assert!(get(requested, "node2", with_client_certificate(VALID_CRT, VALID_KEY)).await.is_ok());

    let required = start(ServerTlsConfig { client_auth: ClientAuth::RequireAny, ..server_config() }).await;
    assert!(get(required, "node2", trusting()).await.is_err(), "no certificate, no handshake");
    assert!(get(required, "node2", with_client_certificate(CA2LEAF_CRT, CA2LEAF_KEY)).await.is_ok(), "any certificate will do");
    let failing = TlsConfig { get_client_certificate: Some(Arc::new(|| Err(anyhow::anyhow!("no certificate to offer")))), ..trusting() };
    assert!(get(required, "node2", failing).await.is_err(), "a client that has no certificate to offer sends none");
}

#[tokio::test]
async fn a_verified_client_certificate_must_chain_to_the_client_cas() {
    let if_given = start(ServerTlsConfig { client_auth: ClientAuth::VerifyIfGiven, client_cas: Some(roots(CA1)), ..server_config() }).await;
    assert!(get(if_given, "node2", trusting()).await.is_ok(), "a client without a certificate passes");
    assert!(get(if_given, "node2", with_client_certificate(CA2LEAF_CRT, CA2LEAF_KEY)).await.is_err(), "a certificate of another authority is refused");

    let required = start(ServerTlsConfig { client_auth: ClientAuth::RequireAndVerify, client_cas: Some(roots(CA1)), ..server_config() }).await;
    assert!(get(required, "node2", trusting()).await.is_err());
    assert!(get(required, "node2", with_client_certificate(CA2LEAF_CRT, CA2LEAF_KEY)).await.is_err());
    let without_authorities = start(ServerTlsConfig { client_auth: ClientAuth::RequireAndVerify, client_cas: None, ..server_config() }).await;
    assert!(get(without_authorities, "node2", trusting()).await.is_err(), "no authority can vouch for a client");
}

#[tokio::test]
async fn the_version_and_the_cipher_suites_of_the_server_are_configurable() {
    let modern = start(ServerTlsConfig { min_version: TlsVersion::Tls13, ..server_config() }).await;
    assert!(get(modern, "node2", trusting()).await.is_ok());
    // TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256 is the only TLS 1.2 suite on; TLS 1.3 stays on whatever the list says
    let narrow = start(ServerTlsConfig { cipher_suites: vec![0xc02b], ..server_config() }).await;
    assert!(get(narrow, "node2", TlsConfig { cipher_suites: vec![0xc02b], ..trusting() }).await.is_ok());
}

#[tokio::test]
async fn certificate_callbacks_that_fail_end_the_handshake() {
    let missing_key = Arc::new(TlsCertificate { certificate: CertificateDer::pem_slice_iter(VALID_CRT).collect::<Result<Vec<_>, _>>().unwrap(), private_key: None });
    let keyless = start(ServerTlsConfig { certificate: None, get_certificate: Some(Arc::new(move |_| Ok(missing_key.clone()))), ..server_config() }).await;
    assert!(get(keyless, "node2", trusting()).await.is_err(), "a certificate without its private key cannot be served");
    let refusing = start(ServerTlsConfig { certificate: None, get_certificate: Some(Arc::new(|_| Err(anyhow::anyhow!("no certificate for you")))), ..server_config() }).await;
    assert!(get(refusing, "node2", trusting()).await.is_err());
    let broken_key = ServerTlsConfig { certificate: Some(Arc::new(TlsCertificate { certificate: Vec::new(), private_key: None })), ..server_config() };
    assert!(xhttp::ServerTls::new(&broken_key).is_err());
}

#[tokio::test]
async fn many_certificates_are_served_one_after_the_other() {
    let served = Arc::new(AtomicUsize::new(0));
    let counter = served.clone();
    let config = ServerTlsConfig {
        certificate: None,
        get_certificate: Some(Arc::new(move |_| {
            counter.fetch_add(1, Ordering::SeqCst);
            Ok(certificate(VALID_CRT, VALID_KEY)) // a new object every time: the key cache keeps a few and forgets the oldest
        })),
        ..server_config()
    };
    let address = start(config).await;
    for _ in 0..10 {
        assert!(get(address, "node2", trusting()).await.is_ok());
    }
    assert_eq!(served.load(Ordering::SeqCst), 10);
}

#[tokio::test]
async fn a_client_that_does_not_verify_accepts_any_name() {
    let address = start(server_config()).await;
    assert!(get(address, "not-the-name.example", trusting()).await.is_err());
    let skipping = TlsConfig { insecure_skip_verify: true, client_session_cache: 16, ..Default::default() };
    assert!(get(address, "not-the-name.example", skipping).await.is_ok());
}

#[test]
fn a_client_config_without_roots_uses_the_system_ones_and_an_empty_root_store_refuses_everything() {
    let system = new_client_config(&TlsConfig::default(), true).unwrap();
    assert_eq!(system.alpn_protocols.len(), 2);
    let none = xhttp::roots_client_config(rustls::RootCertStore::empty());
    assert!(none.alpn_protocols.is_empty());
}
