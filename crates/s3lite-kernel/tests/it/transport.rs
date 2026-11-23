//! `roundtrip`: the request and response bodies, the buffered and streamed exchanges and the reqwest transport, run
//! against a one-shot HTTP server on the loopback interface.
use bytes::Bytes;
use http_body_util::BodyExt;
use s3lite_kernel::domain::kernel::roundtrip::{
    DEFAULT_TRANSPORT, HttpRequest, RoundTripper, async_reader_body, body_reader, collect_response,
    empty_body, full_body, round_trip_ctx,
};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const ANSWER: &[u8] = b"HTTP/1.1 200 OK\r\ncontent-length: 5\r\nconnection: close\r\n\r\nhello";

/// Whether `received` holds a whole request: the headers and the body they announce.
fn is_complete(received: &[u8]) -> bool {
    let text = String::from_utf8_lossy(received).to_ascii_lowercase();
    let Some(head_end) = text.find("\r\n\r\n") else { return false };
    if let Some(announced) = text[..head_end].lines().find_map(|line| line.strip_prefix("content-length: ")) {
        return received.len() >= head_end + 4 + announced.trim().parse::<usize>().unwrap();
    }
    if text[..head_end].contains("transfer-encoding: chunked") {
        return text.ends_with("0\r\n\r\n");
    }
    true
}

/// Serves one request with `ANSWER`; the task returns the raw request.
async fn serve_once() -> (std::net::SocketAddr, tokio::task::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut received = Vec::new();
        let mut chunk = [0u8; 1024];
        while !is_complete(&received) {
            let count = stream.read(&mut chunk).await.unwrap();
            if count == 0 {
                break;
            }
            received.extend_from_slice(&chunk[..count]);
        }
        stream.write_all(ANSWER).await.unwrap();
        stream.shutdown().await.ok();
        String::from_utf8_lossy(&received).into_owned()
    });
    (address, task)
}

fn request(address: std::net::SocketAddr, body: Bytes) -> HttpRequest {
    http::Request::builder().method("PUT").uri(format!("http://{address}/path")).body(body).unwrap()
}

#[tokio::test]
async fn bodies_carry_their_bytes() {
    assert_eq!(full_body(Bytes::from_static(b"data")).collect().await.unwrap().to_bytes(), "data");
    assert!(empty_body().collect().await.unwrap().to_bytes().is_empty());

    let streamed = async_reader_body(std::io::Cursor::new(b"from a reader".to_vec()));
    let mut reader = body_reader(streamed);
    let mut text = String::new();
    reader.read_to_string(&mut text).await.unwrap();
    assert_eq!(text, "from a reader");
}

#[tokio::test]
async fn a_streamed_response_is_collected_into_memory() {
    let response = http::Response::builder().status(201).header("x-test", "1").body(full_body(Bytes::from_static(b"payload"))).unwrap();
    let collected = collect_response(response).await.unwrap();
    assert_eq!((collected.status().as_u16(), collected.headers()["x-test"].to_str().unwrap(), collected.body().as_ref()), (201, "1", &b"payload"[..]));

    let failing = async_reader_body(FailingReader);
    let error = collect_response(http::Response::new(failing)).await.unwrap_err();
    assert_eq!(error.to_string(), "net/http: read response body");
}

struct FailingReader;

impl tokio::io::AsyncRead for FailingReader {
    fn poll_read(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>, _: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Err(std::io::Error::other("source failed")))
    }
}

#[tokio::test]
async fn a_buffered_request_announces_its_length() {
    let (address, server) = serve_once().await;
    let response = reqwest::Client::new().round_trip(request(address, Bytes::from_static(b"ping"))).await.unwrap();
    assert_eq!((response.status().as_u16(), response.body().as_ref()), (200, &b"hello"[..]));
    let received = server.await.unwrap().to_ascii_lowercase();
    assert!(received.starts_with("put /path http/1.1"), "{received}");
    assert!(received.contains("content-length: 4"), "{received}");
    assert!(received.ends_with("ping"), "{received}");
}

#[tokio::test]
async fn an_empty_request_has_an_empty_body() {
    let (address, server) = serve_once().await;
    let response = reqwest::Client::new().round_trip(request(address, Bytes::new())).await.unwrap();
    assert_eq!(response.body().as_ref(), b"hello");
    assert!(server.await.unwrap().to_ascii_lowercase().starts_with("put /path http/1.1"));
}

#[tokio::test]
async fn a_request_of_unknown_length_goes_out_chunked() {
    let (address, server) = serve_once().await;
    let streamed = http::Request::builder().method("PUT").uri(format!("http://{address}/path")).body(async_reader_body(std::io::Cursor::new(b"streamed".to_vec()))).unwrap();
    let response = reqwest::Client::new().round_trip_stream(streamed).await.unwrap();
    assert_eq!(response.body().as_ref(), b"hello");
    let received = server.await.unwrap().to_ascii_lowercase();
    assert!(received.contains("transfer-encoding: chunked"), "{received}");
    assert!(received.contains("streamed"), "{received}");
}

#[tokio::test]
async fn a_shared_transport_delegates_every_exchange() {
    let transport: Arc<dyn RoundTripper> = Arc::new(reqwest::Client::new());
    let (address, server) = serve_once().await;
    assert_eq!(transport.round_trip(request(address, Bytes::from_static(b"a"))).await.unwrap().body().as_ref(), b"hello");
    server.await.unwrap();

    let (address, server) = serve_once().await;
    let streamed = http::Request::builder().method("PUT").uri(format!("http://{address}/")).body(full_body(Bytes::from_static(b"b"))).unwrap();
    assert_eq!(transport.round_trip_stream(streamed).await.unwrap().body().as_ref(), b"hello");
    server.await.unwrap();

    let (address, server) = serve_once().await;
    let streamed = http::Request::builder().method("PUT").uri(format!("http://{address}/")).body(full_body(Bytes::from_static(b"c"))).unwrap();
    let response = transport.round_trip_streaming(streamed).await.unwrap();
    assert_eq!(collect_response(response).await.unwrap().body().as_ref(), b"hello");
    server.await.unwrap();

    let (address, server) = serve_once().await;
    assert_eq!(DEFAULT_TRANSPORT.round_trip(request(address, Bytes::from_static(b"d"))).await.unwrap().body().as_ref(), b"hello");
    server.await.unwrap();
}

#[tokio::test]
async fn an_exchange_ends_with_its_context() {
    let (address, server) = serve_once().await;
    let live = s3lite_ctx::Ctx::background();
    let response = round_trip_ctx(&reqwest::Client::new(), &live, request(address, Bytes::from_static(b"x"))).await.unwrap();
    assert_eq!(response.status().as_u16(), 200);
    server.await.unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let silent = listener.local_addr().unwrap();
    let cancelled = s3lite_ctx::Ctx::background().child();
    cancelled.cancel();
    let error = round_trip_ctx(&reqwest::Client::new(), &cancelled, request(silent, Bytes::from_static(b"x"))).await.unwrap_err();
    assert!(error.to_string().to_lowercase().contains("cancel"), "{error}");
}
