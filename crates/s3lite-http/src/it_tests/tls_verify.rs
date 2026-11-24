//! TLS negative cases (DOS-83): a rejected server certificate, a TLS client talking to a plain HTTP server and a plain HTTP
//! request on a TLS port read like the Go errors (crypto/tls + crypto/x509). The texts are what the Go oracle logs in
//! `scripts/mixed_cluster_smoke.sh --tls --phases tls-expired,tls-san,tls-wrong-ca,tls-plain` as the cause of
//! `grid: <local> re-connecting to <remote>: <text> (<type>) Sleeping <d> (3)`.
//! Certificates (tests/fixtures/go_tls, EC P-256): ca1 signs valid / expired (2020) / san (other.example); ca2 signs ca2leaf.
use rustls::pki_types::{pem::PemObject as _, CertificateDer, PrivateKeyDer};
use crate::internal::http::{accept_tls, go_err_type, go_tls_connect_error, roots_client_config};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const CA1: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/ca1.pem"));
const CA2: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/ca2.pem"));

fn roots(ca: &[u8]) -> rustls::RootCertStore {
    let mut test_empty = rustls::RootCertStore::empty();
    for test_pem_slice_iter in CertificateDer::pem_slice_iter(ca) {
        test_empty.add(test_pem_slice_iter.unwrap()).unwrap();
    }
    test_empty
}

fn server(crt: &[u8], key: &[u8]) -> Arc<rustls::ServerConfig> {
    let certs = CertificateDer::pem_slice_iter(crt).collect::<Result<Vec<_>, _>>().unwrap();
    let key = PrivateKeyDer::from_pem_slice(key).unwrap();
    let dir = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let safe_default_protocol_versions = rustls::ServerConfig::builder_with_provider(dir).with_safe_default_protocol_versions().unwrap();
    Arc::new(safe_default_protocol_versions.with_no_client_auth().with_single_cert(certs, key).unwrap())
}

// handshake - a TLS client (trusting `ca`, asking for `host`) against a server with the given certificate.
async fn handshake(server: Arc<rustls::ServerConfig>, host: &str, ca: &[u8]) -> anyhow::Result<()> {
    let (client_end, server_end) = tokio::io::duplex(16 << 10);
    let acceptor = tokio_rustls::TlsAcceptor::from(server);
    let task = tokio::spawn(async move {
        let _ = acceptor.accept(server_end).await;
    });
    let name = rustls::pki_types::ServerName::try_from(host.to_string()).unwrap();
    let config = Arc::new(roots_client_config(roots(ca)));
    let map_err = tokio_rustls::TlsConnector::from(config).connect(name, client_end).await.map(|_| ()).map_err(go_tls_connect_error);
    task.abort();
    map_err
}

macro_rules! leaf {
    ($n:literal) => {
        server(include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/", $n, ".crt")), include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/", $n, ".key")))
    };
}

#[tokio::test]
async fn valid_certificate_is_accepted() {
    handshake(leaf!("valid"), "node2", CA1).await.unwrap();
}

#[tokio::test]
async fn certificate_of_another_ca_is_an_unknown_authority() {
    let error = handshake(leaf!("ca2leaf"), "node2", CA1).await.unwrap_err();
    assert_eq!(error.to_string(), "tls: failed to verify certificate: x509: certificate signed by unknown authority");
    assert_eq!(go_err_type(&error), "*tls.CertificateVerificationError");
}

#[tokio::test]
async fn trusting_only_another_ca_rejects_every_peer() {
    let error = handshake(leaf!("valid"), "node2", CA2).await.unwrap_err();
    assert_eq!(error.to_string(), "tls: failed to verify certificate: x509: certificate signed by unknown authority");
}

#[tokio::test]
async fn expired_certificate_names_both_times() {
    let error = handshake(leaf!("expired"), "node2", CA1).await.unwrap_err().to_string();
    let head = "tls: failed to verify certificate: x509: certificate has expired or is not yet valid: current time 20";
    assert!(error.starts_with(head), "{}", error);
    assert!(error.ends_with("Z is after 2020-01-02T00:00:00Z"), "{}", error);
}

#[tokio::test]
async fn certificate_without_the_host_lists_its_names() {
    let error = handshake(leaf!("san"), "node2", CA1).await.unwrap_err();
    assert_eq!(error.to_string(), "tls: failed to verify certificate: x509: certificate is valid for other.example, not node2");
}

#[tokio::test]
async fn tls_client_against_a_plain_http_server() {
    let (client_end, mut server_end) = tokio::io::duplex(16 << 10);
    tokio::spawn(async move {
        let _ = server_end.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n").await;
        let _ = server_end.shutdown().await;
    });
    let name = rustls::pki_types::ServerName::try_from("node2".to_string()).unwrap();
    let config = Arc::new(roots_client_config(roots(CA1)));
    let error = tokio_rustls::TlsConnector::from(config).connect(name, client_end).await.map(|_| ()).map_err(go_tls_connect_error).unwrap_err();
    assert_eq!(error.to_string(), "tls: first record does not look like a TLS handshake");
    assert_eq!(go_err_type(&error), "tls.RecordHeaderError");
}

#[tokio::test]
async fn plain_http_request_on_a_tls_port_gets_the_net_http_answer() {
    let (mut client_end, server_end) = tokio::io::duplex(16 << 10);
    client_end.write_all(b"GET /minio/health/live HTTP/1.1\r\nHost: node2\r\n\r\n").await.unwrap();
    assert!(accept_tls(Box::new(server_end)).await.is_err());
    let mut answer = String::new();
    client_end.read_to_string(&mut answer).await.unwrap();
    assert_eq!(answer, "HTTP/1.0 400 Bad Request\r\n\r\nClient sent an HTTP request to an HTTPS server.\n");
}

#[tokio::test]
async fn tls_client_hello_is_accepted_after_the_peek() {
    let (client_end, server_end) = tokio::io::duplex(16 << 10);
    let name = rustls::pki_types::ServerName::try_from("node2".to_string()).unwrap();
    let config = Arc::new(roots_client_config(roots(CA1)));
    let client = tokio::spawn(async move {
        let _ = tokio_rustls::TlsConnector::from(config).connect(name, client_end).await;
    });
    let start = accept_tls(Box::new(server_end)).await.unwrap();
    assert_eq!(start.client_hello().server_name(), Some("node2"));
    client.abort();
}
