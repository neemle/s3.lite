//! The edges of `Transport`: a dialer of the caller, requests it cannot send, answers that break off, and HTTP/2
//! agreed in the TLS handshake.
use crate::common::{app, reply};
use bytes::Bytes;
use rustls::pki_types::{pem::PemObject as _, CertificateDer};
use s3lite_ctx::Ctx;
use s3lite_http::internal::http::{self as x, RoundTripper, Transport};
use s3lite_tlskit::{ServerTlsConfig, TlsCertificate};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const CA1: &[u8] = include_bytes!("../fixtures/reference_tls/ca1.pem");
const VALID_CRT: &[u8] = include_bytes!("../fixtures/reference_tls/valid.crt");
const VALID_KEY: &[u8] = include_bytes!("../fixtures/reference_tls/valid.key");

fn dialing(connection: impl Fn() -> x::Conn + Send + Sync + 'static) -> Transport {
    let mut transport = Transport::default();
    transport.dial_context = Some(Arc::new(move |_ctx, _network: String, _address: String| {
        let connection = connection();
        Box::pin(async move { Ok(connection) })
    }));
    transport
}

async fn failure(transport: &Transport, url: &str) -> String {
    let request = http::Request::builder().uri(url).body(Bytes::new()).unwrap();
    format!("{:#}", transport.round_trip(request).await.unwrap_err())
}

/// A peer that answers the request head with `answer` and closes.
fn peer(answer: &'static [u8]) -> x::Conn {
    let (client, mut server) = tokio::io::duplex(16 << 10);
    tokio::spawn(async move {
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            head.push(server.read_u8().await.unwrap());
        }
        server.write_all(answer).await.unwrap();
    });
    Box::new(client)
}

#[tokio::test]
async fn a_dialer_of_the_caller_carries_the_exchange() {
    let transport = dialing(|| peer(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\npong"));
    let request = http::Request::builder().uri("http://anywhere.test/").body(Bytes::new()).unwrap();
    assert_eq!(transport.round_trip(request).await.unwrap().into_body(), "pong");
}

#[tokio::test]
async fn an_answer_that_breaks_off_is_an_error_of_reading_it() {
    let transport = dialing(|| peer(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nabc"));
    let request = http::Request::builder().uri("http://anywhere.test/").body(x::empty_body()).unwrap();
    let error = transport.round_trip_stream(request).await.unwrap_err();
    assert!(format!("{error:#}").starts_with("net/http: read response body"), "{error:#}");
}

#[tokio::test]
async fn only_http_and_https_are_spoken_and_the_name_must_be_a_server_name() {
    let transport = dialing(|| peer(b""));
    let ftp = failure(&transport, "ftp://anywhere.test/").await;
    assert!(ftp.contains("unsupported protocol scheme \"ftp\""), "{ftp}");
    let label = "a".repeat(64);
    let invalid = failure(&transport, &format!("https://{label}.test/")).await;
    assert!(invalid.contains("tls: invalid server name"), "{invalid}");
}

async fn h2_server() -> std::net::SocketAddr {
    let pair = TlsCertificate::from_pem(VALID_CRT, VALID_KEY).unwrap();
    let alpn_protocols = vec!["h2".to_string(), "http/1.1".to_string()];
    let mut server = x::new_server(vec!["127.0.0.1:0".to_string()]);
    server.use_fallback(app(|request| async move { reply(200, &format!("{:?}", request.version())) }));
    server.use_tls_config(Some(ServerTlsConfig { certificate: Some(Arc::new(pair)), alpn_protocols, ..Default::default() }));
    let server = Arc::new(server);
    let run = server.initialize(&Ctx::background(), |address: &str, error: &anyhow::Error| panic!("listen {address}: {error}")).await.unwrap();
    let address = server.listener.lock().as_ref().unwrap().addrs()[0];
    tokio::spawn(async move {
        let _keep = server.clone();
        let _ = run().await;
    });
    address
}

#[tokio::test]
async fn http2_is_spoken_when_the_handshake_agrees_on_it() {
    let address = h2_server().await;
    let mut roots = rustls::RootCertStore::empty();
    roots.add(CertificateDer::from_pem_slice(CA1).unwrap()).unwrap();
    let mut transport = Transport::default();
    transport.tls_client_config = Some(Box::new(x::TlsConfig { root_c_as: Some(roots), ..Default::default() }));
    transport.force_attempt_http2 = true;
    transport.tls_handshake_timeout = Duration::from_secs(10);
    let request = http::Request::builder().uri(format!("https://{address}/")).body(Bytes::new()).unwrap();
    assert_eq!(transport.round_trip(request).await.unwrap().into_body(), "HTTP/2.0");
}
