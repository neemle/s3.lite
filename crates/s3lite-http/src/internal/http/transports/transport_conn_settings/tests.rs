use super::TransportConnSettings;
use crate::internal::http::dial_dnscache::dial_context_with_lookup_host;
use crate::internal::http::tlsconf::{new_client_config, TlsConfig};
use hyper_util::client::proxy::matcher::Matcher;
use rustls::pki_types::{pem::PemObject as _, CertificateDer, PrivateKeyDer};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

mod target_proxy_and_memory_connector;

const CA1: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls/ca1.pem"));
const VALID_CRT: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls/valid.crt"));
const VALID_KEY: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls/valid.key"));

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

fn one_memory_connection(
    mut settings: TransportConnSettings,
    address: &'static str,
) -> (TransportConnSettings, tokio::io::DuplexStream) {
    let (local, peer) = tokio::io::duplex(1024);
    let local = std::sync::Mutex::new(Some(local));
    settings.dial = Arc::new(move |ctx, network, target| {
        assert_eq!((network.as_str(), target.as_str()), ("tcp", address));
        assert!(!ctx.is_cancelled());
        let stream = local.lock().unwrap().take().expect("only one connection");
        Box::pin(async move { Ok(Box::new(stream) as crate::internal::http::dial_dnscache::Conn) })
    });
    (settings, peer)
}

async fn read_request_head(peer: &mut tokio::io::DuplexStream) -> String {
    let mut head = Vec::new();
    for _ in 0..512 {
        head.push(peer.read_u8().await.unwrap());
        if head.ends_with(b"\r\n\r\n") {
            return String::from_utf8(head).unwrap();
        }
    }
    panic!("request head exceeds the fixture capacity");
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

/// Several providers are built into a process of the whole workspace: the one the tests use is named once.
fn install_provider() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}
