use super::TransportConnSettings;
use crate::internal::http::dial_dnscache::dial_context_with_lookup_host;
use crate::internal::http::tlsconf::{new_client_config, TlsConfig};
use hyper_util::client::proxy::matcher::Matcher;
use rustls::pki_types::{pem::PemObject as _, CertificateDer, PrivateKeyDer};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const CA1: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/ca1.pem"));
const VALID_CRT: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/valid.crt"));
const VALID_KEY: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/valid.key"));

fn settings(proxy: Option<String>, handshake_timeout: Duration) -> TransportConnSettings {
    let mut roots = rustls::RootCertStore::empty();
    for certificate in CertificateDer::pem_slice_iter(CA1) {
        roots.add(certificate.unwrap()).unwrap();
    }
    TransportConnSettings {
        dial: dial_context_with_lookup_host(None, None),
        tls: Arc::new(new_client_config(&TlsConfig { root_c_as: Some(roots), ..Default::default() }, false).unwrap()),
        tls_handshake_timeout: handshake_timeout,
        proxy: proxy.map(|url| Arc::new(Matcher::builder().all(url).build())),
    }
}

async fn listener() -> (tokio::net::TcpListener, std::net::SocketAddr) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    (listener, address)
}

#[tokio::test]
async fn a_uri_without_a_supported_scheme_is_refused() {
    let tcp = settings(None, Duration::ZERO);
    let ftp = tcp.connect("ftp://example.test/".parse().unwrap()).await.err().unwrap();
    assert_eq!(ftp.to_string(), "net/http: unsupported protocol scheme \"ftp\"");
    let relative = tcp.connect(http::Uri::from_static("/relative")).await.err().unwrap();
    assert_eq!(relative.to_string(), "net/http: unsupported protocol scheme \"\"");
}

#[tokio::test]
async fn a_plain_http_request_goes_to_the_proxy_in_absolute_form() {
    let (proxy, address) = listener().await;
    let connected = settings(Some(format!("http://{address}")), Duration::ZERO).connect("http://example.test/".parse().unwrap()).await.unwrap();
    assert!(connected.via_proxy && !connected.negotiated_h2);
    proxy.accept().await.unwrap();
}

#[tokio::test]
async fn a_proxy_that_cannot_be_dialed_or_speaks_another_scheme_fails_the_connection() {
    let (closed, address) = listener().await;
    drop(closed);
    let refused = settings(Some(format!("http://{address}")), Duration::ZERO).connect("http://example.test/".parse().unwrap()).await;
    assert!(refused.is_err());
    let secure = settings(Some("https://127.0.0.1:1".to_string()), Duration::ZERO).connect("http://example.test/".parse().unwrap()).await.err().unwrap();
    assert_eq!(secure.to_string(), "net/http: proxy scheme \"https\" is not supported");
}

/// A proxy that answers the CONNECT with `answer` and then (when it is a 200) runs the TLS server of the target.
async fn tunnel_proxy(answer: &'static str) -> std::net::SocketAddr {
    let (proxy, address) = listener().await;
    tokio::spawn(async move {
        let (mut tcp, _) = proxy.accept().await.unwrap();
        let mut seen = Vec::new();
        let mut byte = [0u8; 1];
        while !seen.ends_with(b"\r\n\r\n") {
            tcp.read_exact(&mut byte).await.unwrap();
            seen.push(byte[0]);
        }
        tcp.write_all(answer.as_bytes()).await.unwrap();
        if answer.starts_with("HTTP/1.1 200") {
            let chain = CertificateDer::pem_slice_iter(VALID_CRT).collect::<Result<Vec<_>, _>>().unwrap();
            let key = PrivateKeyDer::from_pem_slice(VALID_KEY).unwrap();
            let config = rustls::ServerConfig::builder().with_no_client_auth().with_single_cert(chain, key).unwrap();
            let _ = tokio_rustls::TlsAcceptor::from(Arc::new(config)).accept(tcp).await;
        }
    });
    address
}

#[tokio::test]
async fn an_https_target_is_reached_through_a_connect_tunnel_and_a_refused_tunnel_is_an_error() {
    install_provider();
    let address = tunnel_proxy("HTTP/1.1 200 Connection established\r\n\r\n").await;
    let connected = settings(Some(format!("http://{address}")), Duration::from_secs(10)).connect("https://node2:443/".parse().unwrap()).await.unwrap();
    assert!(!connected.via_proxy && !connected.negotiated_h2);
    let refusing = tunnel_proxy("HTTP/1.1 403 Forbidden\r\n\r\n").await;
    let error = settings(Some(format!("http://{refusing}")), Duration::from_secs(10)).connect("https://node2:443/".parse().unwrap()).await.err().unwrap();
    assert!(error.to_string().contains("proxy CONNECT to node2:443 failed"), "{error}");
}

#[tokio::test]
async fn a_server_that_never_answers_the_tls_hello_hits_the_handshake_timeout() {
    let (silent, address) = listener().await;
    let keep = tokio::spawn(async move { silent.accept().await.map(|(tcp, _)| tcp) });
    let error = settings(None, Duration::from_millis(100)).connect(format!("https://127.0.0.1:{}/", address.port()).parse().unwrap()).await.err().unwrap();
    assert_eq!(error.to_string(), "net/http: TLS handshake timeout");
    drop(keep);
}

#[tokio::test]
async fn without_a_handshake_timeout_a_server_that_is_not_tls_fails_with_the_go_text() {
    let (plain, address) = listener().await;
    tokio::spawn(async move {
        let (mut tcp, _) = plain.accept().await.unwrap();
        let mut hello = [0u8; 5];
        tcp.read_exact(&mut hello).await.unwrap();
        tcp.write_all(b"HTTP/1.0 400 Bad Request\r\n\r\nplain text on a TLS port\r\n").await.unwrap();
    });
    let error = settings(None, Duration::ZERO).connect(format!("https://127.0.0.1:{}/", address.port()).parse().unwrap()).await.err().unwrap();
    assert_eq!(error.to_string(), "tls: first record does not look like a TLS handshake");
}

#[tokio::test]
async fn a_plain_target_is_dialed_directly_and_a_loopback_target_never_goes_through_the_proxy() {
    let (target, address) = listener().await;
    let direct = settings(None, Duration::ZERO).connect(format!("http://127.0.0.1:{}/", address.port()).parse().unwrap()).await.unwrap();
    assert!(!direct.via_proxy);
    target.accept().await.unwrap();
    let (target, address) = listener().await;
    let skipping = settings(Some("http://127.0.0.1:1".to_string()), Duration::ZERO).connect(format!("http://127.0.0.1:{}/", address.port()).parse().unwrap()).await.unwrap();
    assert!(!skipping.via_proxy);
    target.accept().await.unwrap();
    let refused = settings(None, Duration::ZERO).connect("http://127.0.0.1:1/".parse().unwrap()).await;
    assert!(refused.err().unwrap().to_string().contains("connection refused"));
}

#[tokio::test]
async fn a_server_that_picks_http2_by_alpn_is_noted() {
    install_provider();
    let (server, address) = listener().await;
    tokio::spawn(async move {
        let (tcp, _) = server.accept().await.unwrap();
        let chain = CertificateDer::pem_slice_iter(VALID_CRT).collect::<Result<Vec<_>, _>>().unwrap();
        let key = PrivateKeyDer::from_pem_slice(VALID_KEY).unwrap();
        let mut config = rustls::ServerConfig::builder().with_no_client_auth().with_single_cert(chain, key).unwrap();
        config.alpn_protocols = vec![b"h2".to_vec()];
        let _held = tokio_rustls::TlsAcceptor::from(Arc::new(config)).accept(tcp).await;
        tokio::time::sleep(Duration::from_secs(5)).await;
    });
    let mut roots = rustls::RootCertStore::empty();
    for certificate in CertificateDer::pem_slice_iter(CA1) {
        roots.add(certificate.unwrap()).unwrap();
    }
    let mut with_h2 = settings(None, Duration::from_secs(10));
    with_h2.tls = Arc::new(new_client_config(&TlsConfig { root_c_as: Some(roots), ..Default::default() }, true).unwrap());
    // the certificate names node2, the dial goes to the listener by the loopback address through the name `localhost`
    let connected = with_h2.connect(format!("https://localhost:{}/", address.port()).parse().unwrap()).await.unwrap();
    assert!(connected.negotiated_h2);
}

#[tokio::test]
async fn a_host_that_is_no_server_name_cannot_be_handshaken() {
    let (client, _server) = tokio::io::duplex(64);
    let error = settings(None, Duration::ZERO).handshake("not a name", Box::new(client)).await.err().unwrap();
    assert!(error.to_string().starts_with("tls: invalid server name \"not a name\""), "{error}");
}

/// Several providers are built into a process of the whole workspace: the one the tests use is named once.
fn install_provider() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}
