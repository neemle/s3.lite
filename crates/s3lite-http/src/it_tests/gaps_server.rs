//! Server paths the other tests leave: a surface and a front service in shutdown or panicking, `Expect` with and without
//! a polled body, panic payloads of every kind, and HTTP/2 over TLS with its connection states and the refused upgrade.
use crate::it_tests::common::{app, read_reply, reply, serve};
use bytes::Bytes;
use futures::future::BoxFuture;
use http_body_util::{BodyExt, Empty};
use rustls::pki_types::{pem::PemObject as _, CertificateDer};
use s3lite_ctx::Ctx;
use crate::internal::http::{self as xhttp, new_client_config, ConnState, TlsConfig};
use s3lite_tlskit::{ServerTlsConfig, TlsCertificate};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const CA1: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/ca1.pem"));
const VALID_CRT: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/valid.crt"));
const VALID_KEY: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/valid.key"));

async fn start(server: xhttp::Server) -> (Arc<xhttp::Server>, std::net::SocketAddr) {
    let server = Arc::new(server);
    let run = server.initialize(&Ctx::background(), |address: &str, error: &anyhow::Error| panic!("listen {address}: {error}")).await.unwrap();
    let address = server.listener.lock().as_ref().unwrap().addrs()[0];
    tokio::spawn(async move {
        let _ = run().await;
    });
    (server, address)
}

async fn read_some(tcp_stream: &mut tokio::net::TcpStream) -> String {
    let mut buffer = vec![0u8; 4096];
    let n = tokio::time::timeout(Duration::from_secs(5), tcp_stream.read(&mut buffer)).await.unwrap().unwrap();
    String::from_utf8_lossy(&buffer[..n]).into_owned()
}

#[tokio::test]
async fn a_surface_of_a_server_in_shutdown_refuses_a_request_on_an_open_connection() {
    let mut server = xhttp::new_server(vec!["127.0.0.1:0".to_string()]);
    server.use_fallback(app(|_request| async { reply(200, "fallback") }));
    server.use_surfaces(vec![xhttp::Surface::new("test", &["/surface/"], app(|_request| async { reply(200, "surface") }))]);
    let (server, address) = start(server).await;
    let mut tcp_stream = tokio::net::TcpStream::connect(address).await.unwrap();
    tcp_stream.write_all(b"GET /surface/a HTTP/1.1\r\nHost: h\r\n\r\n").await.unwrap();
    assert_eq!(read_reply(&mut tcp_stream).await.text(), "surface");
    server.shutdown().unwrap();
    tcp_stream.write_all(b"GET /surface/a HTTP/1.1\r\nHost: h\r\n\r\n").await.unwrap();
    assert!(read_some(&mut tcp_stream).await.starts_with("HTTP/1.1 503"));
}

/// A front service whose call panics.
struct Panicking;

impl xhttp::FrontService for Panicking {
    fn serve(&self, _request: hyper::Request<hyper::body::Incoming>) -> BoxFuture<'static, hyper::Response<xhttp::FrontBody>> {
        Box::pin(async { panic!("the front fell over") })
    }
}

#[tokio::test]
async fn a_front_service_that_panics_is_a_500_and_the_server_keeps_serving() {
    let mut server = xhttp::new_server(vec!["127.0.0.1:0".to_string()]);
    server.use_fallback(app(|_request| async { reply(200, "fallback") }));
    server.use_front_service(Arc::new(Panicking));
    let (_server, address) = start(server).await;
    for _ in 0..2 {
        assert_eq!(crate::it_tests::common::get(address, "/anything").await.status, 500);
    }
}

#[tokio::test]
async fn handler_panics_with_a_formatted_text_or_any_other_payload_are_500s() {
    let (_server, address) = serve(app(|request| async move {
        match request.uri().path() {
            "/text" => {
                let what = request.uri().path().to_string();
                panic!("{what} went wrong")
            }
            _ => std::panic::panic_any(7u32),
        }
    }))
    .await;
    assert_eq!(crate::it_tests::common::get(address, "/text").await.status, 500);
    assert_eq!(crate::it_tests::common::get(address, "/other").await.status, 500);
}

#[tokio::test]
async fn expect_continue_without_a_body_or_with_a_read_body_does_not_close_the_connection() {
    let (_server, address) = serve(app(|request| async move {
        let body = axum::body::to_bytes(request.into_body(), 1 << 20).await.unwrap();
        reply(200, &format!("read {}", body.len()))
    }))
    .await;
    // no body is announced: nothing to wait for
    let mut tcp_stream = tokio::net::TcpStream::connect(address).await.unwrap();
    tcp_stream.write_all(b"GET /x HTTP/1.1\r\nHost: h\r\nExpect: 100-continue\r\n\r\n").await.unwrap();
    let head = read_some(&mut tcp_stream).await.to_ascii_lowercase();
    assert!(head.starts_with("http/1.1 200") && !head.contains("connection: close"), "{head}");
    // the body is read, so the 100 Continue goes out and the connection stays
    let mut tcp_stream = tokio::net::TcpStream::connect(address).await.unwrap();
    tcp_stream.write_all(b"PUT /x HTTP/1.1\r\nHost: h\r\nExpect: 100-continue\r\nContent-Length: 5\r\n\r\n").await.unwrap();
    assert!(read_some(&mut tcp_stream).await.starts_with("HTTP/1.1 100"));
    tcp_stream.write_all(b"hello").await.unwrap();
    let answer = read_reply(&mut tcp_stream).await;
    assert_eq!((answer.status, answer.text().as_str(), answer.header("connection")), (200, "read 5", None));
}

#[tokio::test]
async fn a_response_switching_protocols_to_an_expect_request_keeps_its_connection_header() {
    let (_server, address) = serve(app(|_request| async {
        axum::response::Response::builder().status(101).header("connection", "upgrade").header("upgrade", "test-proto").body(axum::body::Body::empty()).unwrap()
    }))
    .await;
    let mut tcp_stream = tokio::net::TcpStream::connect(address).await.unwrap();
    tcp_stream.write_all(b"POST /up HTTP/1.1\r\nHost: h\r\nExpect: 100-continue\r\nContent-Length: 4\r\nConnection: upgrade\r\nUpgrade: test-proto\r\n\r\n").await.unwrap();
    let text = read_some(&mut tcp_stream).await.to_ascii_lowercase();
    assert!(text.starts_with("http/1.1 101") && text.contains("connection: upgrade"), "{text}");
}

fn certificate() -> Arc<TlsCertificate> {
    Arc::new(TlsCertificate::from_pem(VALID_CRT, VALID_KEY).unwrap())
}

type Seen = Arc<parking_lot::Mutex<Vec<(ConnState, bool)>>>;

/// An HTTP/2 capable TLS server; the callback records every state with whether the object it got is the TLS state.
async fn start_h2(router: axum::Router) -> (std::net::SocketAddr, Seen) {
    let seen: Seen = Default::default();
    let mut server = xhttp::new_server(vec!["127.0.0.1:0".to_string()]);
    server.use_fallback(router).use_tls_config(Some(ServerTlsConfig {
        certificate: Some(certificate()),
        alpn_protocols: vec!["h2".to_string(), "http/1.1".to_string()],
        ..Default::default()
    }));
    let recorder = seen.clone();
    server.http_server.get_mut().conn_state = Some(Arc::new(move |connection: &dyn std::any::Any, state| {
        recorder.lock().push((state, connection.is::<s3lite_tlskit::TlsConnInfo>()));
    }));
    let (server, address) = start(server).await;
    std::mem::forget(server);
    (address, seen)
}

async fn h2_client(address: std::net::SocketAddr) -> hyper::client::conn::http2::SendRequest<Empty<Bytes>> {
    let mut roots = rustls::RootCertStore::empty();
    for certificate in CertificateDer::pem_slice_iter(CA1) {
        roots.add(certificate.unwrap()).unwrap();
    }
    let config = Arc::new(new_client_config(&TlsConfig { root_c_as: Some(roots), ..Default::default() }, true).unwrap());
    let tcp = tokio::net::TcpStream::connect(address).await.unwrap();
    let name = rustls::pki_types::ServerName::try_from("node2".to_string()).unwrap();
    let tls = tokio_rustls::TlsConnector::from(config).connect(name, tcp).await.unwrap();
    assert_eq!(tls.get_ref().1.alpn_protocol(), Some(b"h2".as_slice()));
    let (sender, connection) = hyper::client::conn::http2::handshake(hyper_util::rt::TokioExecutor::new(), hyper_util::rt::TokioIo::new(tls)).await.unwrap();
    tokio::spawn(connection);
    sender
}

#[tokio::test]
async fn two_requests_in_flight_on_one_http2_connection_count_once_and_an_upgrade_is_refused() {
    let barrier = Arc::new(tokio::sync::Barrier::new(2));
    let (address, seen) = start_h2(app(move |request| {
        let barrier = barrier.clone();
        async move {
            if request.uri().path() == "/upgrade" {
                let metadata = request.extensions().get::<xhttp::ConnMeta>().cloned().unwrap();
                return reply(200, &metadata.take_upgrade().err().unwrap().to_string());
            }
            barrier.wait().await; // both requests are in flight at the same time
            reply(200, "multiplexed")
        }
    }))
    .await;
    let mut sender = h2_client(address).await;
    let request = |path: &str| hyper::Request::builder().uri(format!("https://node2{path}")).body(Empty::<Bytes>::new()).unwrap();
    let (first, second) = tokio::join!(sender.send_request(request("/a")), sender.clone().send_request(request("/b")));
    for response in [first.unwrap(), second.unwrap()] {
        assert_eq!(response.collect().await.unwrap().to_bytes(), "multiplexed");
    }
    let upgrade = sender.send_request(request("/upgrade")).await.unwrap().collect().await.unwrap().to_bytes();
    assert_eq!(upgrade, "http: HTTP/2 connections cannot be upgraded");
    // the states of an HTTP/2 connection are reported with its TLS state, not the deadline handle
    let states = seen.lock().clone();
    assert!(states.iter().any(|(state, tls)| *state == ConnState::StateActive && *tls), "{states:?}");
    drop(sender);
}
