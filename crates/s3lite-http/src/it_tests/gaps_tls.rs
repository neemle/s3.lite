//! TLS 1.2 handshakes (the signature checks of TLS 1.2 are other functions than the TLS 1.3 ones), and a client hello
//! that is garbled after its record header.
use rustls::pki_types::{pem::PemObject as _, CertificateDer, PrivateKeyDer};
use s3lite_ctx::Ctx;
use crate::internal::http::{self as xhttp, accept_tls, new_client_config, roots_client_config, TlsConfig};
use s3lite_tlskit::{ClientAuth, ServerTlsConfig, TlsCertificate};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const CA1: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/ca1.pem"));
const VALID_CRT: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/valid.crt"));
const VALID_KEY: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/valid.key"));

fn roots() -> rustls::RootCertStore {
    let mut store = rustls::RootCertStore::empty();
    for certificate in CertificateDer::pem_slice_iter(CA1) {
        store.add(certificate.unwrap()).unwrap();
    }
    store
}

fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::aws_lc_rs::default_provider())
}

fn chain() -> (Vec<CertificateDer<'static>>, PrivateKeyDer<'static>) {
    (CertificateDer::pem_slice_iter(VALID_CRT).collect::<Result<Vec<_>, _>>().unwrap(), PrivateKeyDer::from_pem_slice(VALID_KEY).unwrap())
}

/// The server of a TLS 1.2 only peer.
fn tls12_server() -> Arc<rustls::ServerConfig> {
    let (certs, key) = chain();
    let builder = rustls::ServerConfig::builder_with_provider(provider()).with_protocol_versions(&[&rustls::version::TLS12]).unwrap();
    Arc::new(builder.with_no_client_auth().with_single_cert(certs, key).unwrap())
}

async fn handshake(server: Arc<rustls::ServerConfig>, client: Arc<rustls::ClientConfig>) -> std::io::Result<u16> {
    let (client_end, server_end) = tokio::io::duplex(16 << 10);
    let acceptor = tokio_rustls::TlsAcceptor::from(server);
    tokio::spawn(async move {
        let _ = acceptor.accept(server_end).await;
    });
    let name = rustls::pki_types::ServerName::try_from("node2".to_string()).unwrap();
    let stream = tokio_rustls::TlsConnector::from(client).connect(name, client_end).await?;
    Ok(u16::from(stream.get_ref().1.protocol_version().unwrap()))
}

#[tokio::test]
async fn a_tls12_server_is_verified_by_the_go_verifier_and_the_verifier_that_skips() {
    let verified = Arc::new(roots_client_config(roots()));
    assert_eq!(handshake(tls12_server(), verified).await.unwrap(), 0x0303);
    let skipping = Arc::new(new_client_config(&TlsConfig { insecure_skip_verify: true, ..Default::default() }, false).unwrap());
    assert_eq!(handshake(tls12_server(), skipping).await.unwrap(), 0x0303);
}

#[tokio::test]
async fn a_tls12_client_certificate_is_taken_over_without_a_verification_of_its_chain() {
    let mut server = xhttp::new_server(vec!["127.0.0.1:0".to_string()]);
    server.use_fallback(crate::it_tests::common::app(|_request| async { crate::it_tests::common::reply(200, "secure") })).use_tls_config(Some(ServerTlsConfig {
        certificate: Some(Arc::new(TlsCertificate::from_pem(VALID_CRT, VALID_KEY).unwrap())),
        client_auth: ClientAuth::RequireAny,
        alpn_protocols: vec!["http/1.1".to_string()],
        ..Default::default()
    }));
    let server = Arc::new(server);
    let run = server.initialize(&Ctx::background(), |address: &str, error: &anyhow::Error| panic!("listen {address}: {error}")).await.unwrap();
    let address = server.listener.lock().as_ref().unwrap().addrs()[0];
    tokio::spawn(async move {
        let _keep = server.clone();
        let _ = run().await;
    });
    let (certs, key) = chain();
    let builder = rustls::ClientConfig::builder_with_provider(provider()).with_protocol_versions(&[&rustls::version::TLS12]).unwrap();
    let client = Arc::new(builder.with_root_certificates(roots()).with_client_auth_cert(certs, key).unwrap());
    let tcp = tokio::net::TcpStream::connect(address).await.unwrap();
    let name = rustls::pki_types::ServerName::try_from("node2".to_string()).unwrap();
    let mut tls = tokio_rustls::TlsConnector::from(client).connect(name, tcp).await.unwrap();
    tls.write_all(b"GET / HTTP/1.1\r\nHost: node2\r\nConnection: close\r\n\r\n").await.unwrap();
    let mut out = Vec::new();
    let _ = tls.read_to_end(&mut out).await;
    assert!(String::from_utf8_lossy(&out).starts_with("HTTP/1.1 200"));
}

#[tokio::test]
async fn a_hello_that_is_garbled_after_a_tls_record_header_is_an_error() {
    let (mut peer, ours) = tokio::io::duplex(1024);
    peer.write_all(&[0x16, 0x03, 0x01, 0x00, 0x05, 1, 2, 3, 4, 5]).await.unwrap();
    drop(peer);
    assert!(accept_tls(Box::new(ours)).await.is_err());
}
