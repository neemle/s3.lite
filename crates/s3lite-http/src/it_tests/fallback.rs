//! The fallback service of the server: what it answers when nothing else claims a request, the checks the server makes
//! before it runs (`Expect`), and the protocol switch (`ConnMeta::take_upgrade`).
use crate::it_tests::common::{app, get, reply, serve};
use crate::internal::http as xhttp;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[tokio::test]
async fn the_not_found_fallback_answers_like_net_http() {
    let (_srv, address) = serve(xhttp::not_found_fallback()).await;
    let response = get(address, "/anything").await;
    assert_eq!((response.status, response.text().as_str()), (404, "404 page not found\n"));
    assert_eq!(response.header("content-type"), Some("text/plain; charset=utf-8"));
    assert_eq!(response.header("x-content-type-options"), Some("nosniff"));
}

#[tokio::test]
async fn a_server_without_a_fallback_refuses_to_serve() {
    let server = std::sync::Arc::new(xhttp::new_server(vec!["127.0.0.1:0".to_string()]));
    let run = server.initialize(&s3lite_ctx::Ctx::background(), |listen_address: &str, error: &anyhow::Error| panic!("listen {listen_address}: {error}")).await.unwrap();
    assert_eq!(run().await.unwrap_err().to_string(), "http: nil Handler");
}

#[tokio::test]
async fn an_expect_header_without_100_continue_is_refused_with_417() {
    let (_srv, address) = serve(app(|_req| async { reply(200, "served") })).await;
    let mut tcp_stream = tokio::net::TcpStream::connect(address).await.unwrap();
    tcp_stream.write_all(b"GET / HTTP/1.1\r\nHost: h\r\nExpect: something-else\r\nConnection: close\r\n\r\n").await.unwrap();
    let mut out = Vec::new();
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), tcp_stream.read_to_end(&mut out)).await;
    let text = String::from_utf8_lossy(&out);
    assert!(text.starts_with("HTTP/1.1 417"), "{text}");
    assert!(!text.contains("served"), "{text}");
}

#[tokio::test]
async fn a_request_that_did_not_ask_for_its_body_is_answered_with_connection_close() {
    // "Expect: 100-continue" and nobody reads the body: no 100 Continue goes out, so the connection must not be reused
    let (_srv, address) = serve(app(|_req| async { reply(403, "denied") })).await;
    let mut tcp_stream = tokio::net::TcpStream::connect(address).await.unwrap();
    tcp_stream.write_all(b"PUT /o HTTP/1.1\r\nHost: h\r\nExpect: 100-continue\r\nContent-Length: 1000000\r\n\r\n").await.unwrap();
    let mut out = vec![0u8; 1024];
    let n = tokio::time::timeout(std::time::Duration::from_secs(5), tcp_stream.read(&mut out)).await.unwrap().unwrap();
    let text = String::from_utf8_lossy(&out[..n]).to_ascii_lowercase();
    assert!(text.starts_with("http/1.1 403"), "{text}");
    assert!(text.contains("connection: close"), "{text}");
}

/// A route that switches protocols: answers 101 and writes a greeting on the raw connection.
fn upgrade_app() -> axum::Router {
    app(|request| async move {
        let metadata = request.extensions().get::<xhttp::ConnMeta>().cloned().unwrap();
        let armed = metadata.take_upgrade().unwrap();
        tokio::spawn(async move {
            let mut up = armed.await.unwrap();
            let seen = String::from_utf8_lossy(&up.buffered).into_owned();
            up.io.write_all(format!("hello after the switch, buffered={seen}").as_bytes()).await.unwrap();
            up.io.shutdown().await.unwrap();
        });
        axum::response::Response::builder()
            .status(101)
            .header("connection", "upgrade")
            .header("upgrade", "test-proto")
            .body(axum::body::Body::empty())
            .unwrap()
    })
}

#[tokio::test]
async fn a_protocol_switch_hands_the_raw_connection_to_the_handler() {
    let (_srv, address) = serve(upgrade_app()).await;
    let mut tcp_stream = tokio::net::TcpStream::connect(address).await.unwrap();
    tcp_stream.write_all(b"GET /up HTTP/1.1\r\nHost: h\r\nConnection: upgrade\r\nUpgrade: test-proto\r\n\r\n").await.unwrap();
    let mut out = Vec::new();
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), tcp_stream.read_to_end(&mut out)).await;
    let text = String::from_utf8_lossy(&out);
    assert!(text.starts_with("HTTP/1.1 101"), "{text}");
    assert!(text.contains("hello after the switch"), "{text}");
}
