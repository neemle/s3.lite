//! The front service of the server: it answers every request that no surface claimed (the fallback is not asked), the
//! request carries the facts of its connection, and the gate of the server (in-flight count, shutdown refusal, `Expect`
//! check) applies to it like to any other service.
use crate::it_tests::common::{app, get, reply};
use futures::future::BoxFuture;
use http_body_util::BodyExt;
use crate::internal::http as xhttp;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Answers `front <method> <path> peer=<ip:port> tls=<bool>` to everything.
struct Echo;

impl xhttp::FrontService for Echo {
    fn serve(&self, req: hyper::Request<hyper::body::Incoming>) -> BoxFuture<'static, hyper::Response<xhttp::FrontBody>> {
        let metadata = req.extensions().get::<xhttp::ConnMeta>().cloned();
        let line = match metadata {
            Some(facts) => format!("front {} {} peer={} tls={}", req.method(), req.uri().path(), facts.remote, facts.tls.is_some()),
            None => "front without connection facts".to_string(),
        };
        Box::pin(async move {
            let body = http_body_util::Full::new(bytes::Bytes::from(line)).map_err(|never| match never {});
            hyper::Response::new(body.boxed_unsync())
        })
    }
}

async fn serve_with_front(surface_prefix: &'static str) -> (Arc<xhttp::Server>, SocketAddr) {
    let mut srv = xhttp::new_server(vec!["127.0.0.1:0".to_string()]);
    srv.use_fallback(app(|_req| async { reply(200, "fallback") }));
    srv.use_surfaces(vec![xhttp::Surface::new("test", &[surface_prefix], app(|_req| async { reply(200, "surface") }))]);
    srv.use_front_service(Arc::new(Echo));
    let srv = Arc::new(srv);
    let run = srv.initialize(&s3lite_ctx::Ctx::background(), |listen_address: &str, error: &anyhow::Error| panic!("listen {listen_address}: {error}")).await.unwrap();
    tokio::spawn(async move {
        let _ = run().await;
    });
    let address = srv.listener.lock().as_ref().unwrap().addrs()[0];
    (srv, address)
}

#[tokio::test]
async fn the_front_answers_what_no_surface_claims_with_the_facts_of_the_connection() {
    let (_srv, address) = serve_with_front("/surface/").await;
    let response = get(address, "/bucket/key?uploads").await;
    assert_eq!(response.status, 200);
    let text = response.text();
    assert!(text.starts_with("front GET /bucket/key peer=127.0.0.1:"), "{text}");
    assert!(text.ends_with("tls=false"), "a plain connection carries no TLS state: {text}");
    // every shape goes to the front, including the ones an S3 router would call unknown
    for path in ["/", "/minio/anything", "//", "/b?bogus"] {
        assert!(get(address, path).await.text().starts_with("front "), "{path}");
    }
}

#[tokio::test]
async fn a_surface_is_asked_before_the_front() {
    let (_srv, address) = serve_with_front("/surface/").await;
    assert_eq!(get(address, "/surface/x").await.text(), "surface");
}

#[tokio::test]
async fn a_request_of_the_front_is_counted_in_flight_and_given_back() {
    let (server, address) = serve_with_front("/surface/").await;
    assert_eq!(server.get_request_count(), 0);
    let _ = get(address, "/b/k").await;
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while server.get_request_count() != 0 {
        assert!(std::time::Instant::now() < until, "request counter leaked: {}", server.get_request_count());
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn an_expect_header_without_100_continue_is_refused_before_the_front_runs() {
    let (_srv, address) = serve_with_front("/surface/").await;
    let mut tcp_stream = tokio::net::TcpStream::connect(address).await.unwrap();
    tcp_stream.write_all(b"GET /b/k HTTP/1.1\r\nHost: h\r\nExpect: something-else\r\nConnection: close\r\n\r\n").await.unwrap();
    let mut out = Vec::new();
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), tcp_stream.read_to_end(&mut out)).await;
    let text = String::from_utf8_lossy(&out);
    assert!(text.starts_with("HTTP/1.1 417") && !text.contains("front"), "{text}");
}

#[tokio::test]
async fn a_server_in_shutdown_refuses_a_request_of_the_front() {
    let (server, address) = serve_with_front("/surface/").await;
    // an open connection stays after the listener closed: the request on it meets the shutdown flag
    let mut tcp_stream = tokio::net::TcpStream::connect(address).await.unwrap();
    tcp_stream.write_all(b"GET /b/k HTTP/1.1\r\nHost: h\r\n\r\n").await.unwrap();
    let first = crate::it_tests::common::read_reply(&mut tcp_stream).await;
    assert_eq!(first.status, 200);
    server.shutdown().unwrap();
    tcp_stream.write_all(b"GET /b/k HTTP/1.1\r\nHost: h\r\n\r\n").await.unwrap();
    let mut buffer = vec![0u8; 1024];
    let n = tokio::time::timeout(std::time::Duration::from_secs(5), tcp_stream.read(&mut buffer)).await.unwrap().unwrap();
    let text = String::from_utf8_lossy(&buffer[..n]);
    assert!(text.starts_with("HTTP/1.1 503"), "{text}");
}
