//! The client side over real sockets: plain HTTP/2 and TLS, the address and configuration errors of `dial`, and a
//! pipe that serves one connection only.
use crate::it_tests::common::{Fake, KEY, SECRET, serve};
use hyper_util::rt::{TokioExecutor, TokioIo};
use hyper_util::service::TowerToHyperService;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject as _};
use crate::pb;
use std::sync::Arc;
use tokio::net::TcpListener;
use tonic::Code;

const CA_PEM: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/ca1.pem"));
const SERVER_CERTIFICATE: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/valid.crt"));
const SERVER_KEY: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/valid.key"));

fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::aws_lc_rs::default_provider())
}

fn server_tls() -> Arc<rustls::ServerConfig> {
    let certificates: Vec<CertificateDer<'static>> = CertificateDer::pem_slice_iter(SERVER_CERTIFICATE).map(|certificate| certificate.unwrap()).collect();
    let key = PrivateKeyDer::from_pem_slice(SERVER_KEY).unwrap();
    let config = rustls::ServerConfig::builder_with_provider(provider()).with_safe_default_protocol_versions().unwrap().with_no_client_auth().with_single_cert(certificates, key).unwrap();
    Arc::new(config)
}

/// A client configuration that trusts the test CA; `with_h2` makes it offer ALPN `h2` itself.
fn client_tls(with_h2: bool) -> Arc<rustls::ClientConfig> {
    let mut roots = rustls::RootCertStore::empty();
    roots.add_parsable_certificates(CertificateDer::pem_slice_iter(CA_PEM).flatten());
    let mut config = rustls::ClientConfig::builder_with_provider(provider()).with_safe_default_protocol_versions().unwrap().with_root_certificates(roots).with_no_client_auth();
    config.alpn_protocols = if with_h2 { vec![b"h2".to_vec()] } else { Vec::new() };
    Arc::new(config)
}

/// Serves the Site service on a loopback port (TLS when `tls` is given); returns the port.
async fn listen(fake: &Fake, tls: Option<Arc<rustls::ServerConfig>>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let service = TowerToHyperService::new(crate::routes(fake.clone()));
    tokio::spawn(async move {
        while let Ok((tcp, _)) = listener.accept().await {
            let (service, tls) = (service.clone(), tls.clone());
            tokio::spawn(serve_site_connection(tcp, tls, service));
        }
    });
    port
}

/// Serves one accepted connection over HTTP/2, after the TLS handshake when `tls` is given.
async fn serve_site_connection(tcp: tokio::net::TcpStream, tls: Option<Arc<rustls::ServerConfig>>, service: TowerToHyperService<tonic::service::Routes>) {
    let builder = hyper::server::conn::http2::Builder::new(TokioExecutor::new());
    match tls {
        Some(config) => {
            if let Ok(stream) = tokio_rustls::TlsAcceptor::from(config).accept(tcp).await {
                let _ = builder.serve_connection(TokioIo::new(stream), service).await;
            }
        }
        None => {
            let _ = builder.serve_connection(TokioIo::new(tcp), service).await;
        }
    }
}

#[tokio::test]
async fn a_plain_http2_peer_is_called_over_tcp() {
    let port = listen(&Fake::default(), None).await;
    let mut rpc = crate::dial(&format!("127.0.0.1:{port}"), false, None, KEY, SECRET).unwrap();
    assert_eq!(rpc.info(pb::Empty {}).await.unwrap().into_inner().deployment_id, "dep-1");
}

#[tokio::test]
async fn a_tls_peer_is_called_with_or_without_h2_in_the_client_configuration() {
    let port = listen(&Fake::default(), Some(server_tls())).await;
    for with_h2 in [false, true] {
        let mut rpc = crate::dial(&format!("localhost:{port}"), true, Some(client_tls(with_h2)), KEY, SECRET).unwrap();
        assert_eq!(rpc.info(pb::Empty {}).await.unwrap().into_inner().deployment_id, "dep-1");
    }
}

#[tokio::test]
async fn a_peer_with_an_untrusted_certificate_is_unavailable() {
    let port = listen(&Fake::default(), Some(server_tls())).await;
    let untrusted = Arc::new(rustls::ClientConfig::builder_with_provider(provider()).with_safe_default_protocol_versions().unwrap().with_root_certificates(rustls::RootCertStore::empty()).with_no_client_auth());
    let mut rpc = crate::dial(&format!("localhost:{port}"), true, Some(untrusted), KEY, SECRET).unwrap();
    assert_eq!(rpc.info(pb::Empty {}).await.unwrap_err().code(), Code::Unavailable);
}

#[tokio::test]
async fn a_peer_nobody_listens_at_is_unavailable() {
    let port = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().port();
    let mut rpc = crate::dial(&format!("127.0.0.1:{port}"), false, None, KEY, SECRET).unwrap();
    assert_eq!(rpc.info(pb::Empty {}).await.unwrap_err().code(), Code::Unavailable);
}

#[tokio::test]
async fn addresses_without_a_port_get_the_scheme_default_and_connect_lazily() {
    crate::dial("peer.example.com", false, None, KEY, SECRET).unwrap();
    crate::dial("[::1]", true, Some(client_tls(false)), KEY, SECRET).unwrap();
}

fn refusal<T>(result: anyhow::Result<T>) -> String {
    match result {
        Ok(_) => panic!("the peer was accepted"),
        Err(error) => error.to_string(),
    }
}

#[tokio::test]
async fn a_bad_address_a_bad_name_or_a_missing_configuration_is_refused_at_once() {
    let dial = |host_port: &str, secure: bool| refusal(crate::dial(host_port, secure, None, KEY, SECRET));
    assert_eq!(dial("not a peer", false), "bad peer address not a peer");
    assert!(dial("-bad.example:9000", false).starts_with("bad peer name -bad.example:9000"));
    assert_eq!(dial("peer.example.com:9000", true), "no TLS configuration for the https peer peer.example.com:9000");
}

#[tokio::test]
async fn an_account_name_that_is_no_header_value_is_refused() {
    assert_eq!(refusal(crate::dial("127.0.0.1:9", false, None, "bad\nkey", SECRET)), "bad account name bad\nkey");
    assert_eq!(refusal(crate::over(serve(&Fake::default()), "bad\nkey", SECRET)), "bad account name bad\nkey");
}

#[tokio::test]
async fn a_pipe_serves_one_connection_and_a_second_one_is_refused() {
    let fake = Fake::default();
    let (client_io, server_io) = tokio::io::duplex(1 << 20);
    let service = TowerToHyperService::new(crate::routes(fake));
    let server = tokio::spawn(async move { hyper::server::conn::http2::Builder::new(TokioExecutor::new()).serve_connection(TokioIo::new(server_io), service).await });
    let mut rpc = crate::over(client_io, KEY, SECRET).unwrap();
    rpc.info(pb::Empty {}).await.unwrap();
    server.abort();
    let _ = server.await;
    for _ in 0..2 {
        assert_eq!(rpc.info(pb::Empty {}).await.unwrap_err().code(), Code::Unavailable);
    }
}
