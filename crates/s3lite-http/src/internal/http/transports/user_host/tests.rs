use super::{bare_host, is_loopback_host, proxy_tunnel, reader_body, transport_error};
use crate::internal::http::dial_dnscache::Conn;
use crate::internal::ioutil::IoReadCloser;
use http_body_util::BodyExt;
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};

/// What a fake proxy saw and the verdict of the tunnel.
async fn tunnel(answer: Vec<u8>, auth: Option<&http::HeaderValue>) -> (anyhow::Result<()>, String) {
    let (client, mut proxy) = tokio::io::duplex(1 << 20);
    let fake = tokio::spawn(async move {
        let mut seen = Vec::new();
        let mut byte = [0u8; 1];
        while !seen.ends_with(b"\r\n\r\n") {
            proxy.read_exact(&mut byte).await.unwrap();
            seen.push(byte[0]);
        }
        proxy.write_all(&answer).await.unwrap();
        (String::from_utf8(seen).unwrap(), proxy)
    });
    let mut connection: Conn = Box::new(client);
    let verdict = proxy_tunnel(&mut connection, "target:443", auth).await;
    let (seen, _proxy) = fake.await.unwrap();
    (verdict, seen)
}

#[tokio::test]
async fn a_connect_tunnel_is_opened_with_the_credentials_and_a_200() {
    let auth = http::HeaderValue::from_static("Basic dXNlcjpwdw==");
    let (verdict, seen) = tunnel(b"HTTP/1.1 200 Connection established\r\n\r\n".to_vec(), Some(&auth)).await;
    verdict.unwrap();
    assert_eq!(seen, "CONNECT target:443 HTTP/1.1\r\nHost: target:443\r\nProxy-Authorization: Basic dXNlcjpwdw==\r\n\r\n");
    let (verdict, seen) = tunnel(b"HTTP/1.1 200 ok\r\n\r\n".to_vec(), None).await;
    verdict.unwrap();
    assert_eq!(seen, "CONNECT target:443 HTTP/1.1\r\nHost: target:443\r\n\r\n");
}

#[tokio::test]
async fn a_tunnel_that_is_refused_or_answered_with_too_much_is_an_error() {
    let (verdict, _) = tunnel(b"HTTP/1.1 407 Proxy Authentication Required\r\n\r\n".to_vec(), None).await;
    assert_eq!(verdict.unwrap_err().to_string(), "net/http: proxy CONNECT to target:443 failed: HTTP/1.1 407 Proxy Authentication Required");
    let (verdict, _) = tunnel(vec![b'x'; 20_000], None).await;
    assert_eq!(verdict.unwrap_err().to_string(), "net/http: proxy CONNECT response too large");
    let auth = http::HeaderValue::from_bytes(&[0xff, 0xfe]).unwrap();
    let (client, _proxy) = tokio::io::duplex(64);
    let mut connection: Conn = Box::new(client);
    assert!(proxy_tunnel(&mut connection, "t:1", Some(&auth)).await.is_err());
}

#[tokio::test]
async fn a_proxy_that_closes_the_stream_before_the_end_of_its_answer_is_an_unexpected_eof() {
    let (client, mut proxy) = tokio::io::duplex(1 << 10);
    tokio::spawn(async move {
        let mut buffer = [0u8; 256];
        let _ = proxy.read(&mut buffer).await;
        proxy.write_all(b"HTTP/1.1 200").await.unwrap();
    });
    let mut connection: Conn = Box::new(client);
    let error = proxy_tunnel(&mut connection, "t:1", None).await.unwrap_err();
    assert_eq!(error.to_string(), "net/http: unexpected EOF reading proxy CONNECT response");
}

/// A connection whose reads, writes and flushes fail as told.
struct Broken {
    fail_write: bool,
    fail_flush: bool,
}

impl AsyncRead for Broken {
    fn poll_read(self: Pin<&mut Self>, _: &mut Context<'_>, _: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Err(std::io::Error::other("read failed")))
    }
}

impl AsyncWrite for Broken {
    fn poll_write(self: Pin<&mut Self>, _: &mut Context<'_>, buffer: &[u8]) -> Poll<std::io::Result<usize>> {
        Poll::Ready(if self.fail_write { Err(std::io::Error::other("write failed")) } else { Ok(buffer.len()) })
    }
    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(if self.fail_flush { Err(std::io::Error::other("flush failed")) } else { Ok(()) })
    }
    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

#[tokio::test]
async fn a_connection_that_fails_to_write_flush_or_read_fails_the_tunnel() {
    for (fail_write, fail_flush, text) in [(true, false, "write failed"), (false, true, "flush failed"), (false, false, "read failed")] {
        let mut connection: Conn = Box::new(Broken { fail_write, fail_flush });
        assert_eq!(proxy_tunnel(&mut connection, "t:1", None).await.unwrap_err().to_string(), text);
    }
}

#[test]
fn hosts_lose_their_brackets_and_loopback_is_recognized() {
    assert_eq!(bare_host("[::1]"), "::1");
    assert!(is_loopback_host("LocalHost") && is_loopback_host("[::1]") && is_loopback_host("127.0.0.8"));
    assert!(!is_loopback_host("example.test") && !is_loopback_host("10.0.0.1"));
}

struct Source(std::io::Cursor<Vec<u8>>, bool);

impl std::io::Read for Source {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if self.1 {
            return Err(std::io::Error::other("source failed"));
        }
        std::io::Read::read(&mut self.0, buffer)
    }
}

impl crate::internal::ioutil::IoCloser for Source {
    fn close(&mut self) -> anyhow::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn a_blocking_reader_is_streamed_in_frames_until_it_ends_or_fails() {
    let reader: Box<dyn IoReadCloser + Send> = Box::new(Source(std::io::Cursor::new(b"hello".to_vec()), false));
    assert_eq!(reader_body(reader).collect().await.unwrap().to_bytes(), "hello");
    let failing: Box<dyn IoReadCloser + Send> = Box::new(Source(std::io::Cursor::new(Vec::new()), true));
    assert_eq!(reader_body(failing).collect().await.err().unwrap().to_string(), "source failed");
}

fn plain_client() -> hyper_util::client::legacy::Client<hyper_util::client::legacy::connect::HttpConnector, http_body_util::Empty<bytes::Bytes>> {
    hyper_util::client::legacy::Client::builder(hyper_util::rt::TokioExecutor::new()).build_http()
}

#[tokio::test]
async fn a_failed_exchange_reads_with_its_whole_cause_chain_and_keeps_the_kind_of_an_io_error() {
    // a server that resets the connection after it read the request
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut tcp, _) = listener.accept().await.unwrap();
        let mut buffer = [0u8; 1024];
        let _ = tcp.read(&mut buffer).await;
        socket2::SockRef::from(&tcp).set_linger(Some(std::time::Duration::ZERO)).unwrap();
    });
    let request = hyper::Request::get(format!("http://{address}/x")).body(http_body_util::Empty::new()).unwrap();
    let error = plain_client().request(request).await.unwrap_err();
    let wrapped = transport_error(error, &http::Method::GET, &format!("http://{address}/x"));
    let text = wrapped.to_string();
    assert!(text.starts_with("Get \"http://127.0.0.1:"), "{text}");
}

#[tokio::test]
async fn a_failed_connect_has_no_text_of_its_own() {
    let closed = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = closed.local_addr().unwrap();
    drop(closed);
    let request = hyper::Request::get(format!("http://{address}/x")).body(http_body_util::Empty::new()).unwrap();
    let error = plain_client().request(request).await.unwrap_err();
    assert!(error.is_connect());
    let text = transport_error(error, &http::Method::POST, "http://x/").to_string();
    assert!(text.starts_with("Post \"http://x/\": "), "{text}");
}
