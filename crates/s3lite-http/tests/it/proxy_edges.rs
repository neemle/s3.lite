//! The proxy of the environment when it has no credentials, cannot be reached or breaks, and the hosts that never go
//! through it. A child process, as in `proxy`.
use crate::proxy::{failure, proxied, run_child, CASE};
use bytes::Bytes;
use s3lite_http::internal::http::{self as x, RoundTripper};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, ReadBuf};

/// A connection to a proxy that fails at one step.
#[derive(Clone, Copy, PartialEq)]
enum Broken {
    Write,
    Flush,
    Read,
}

fn broken<T>() -> Poll<std::io::Result<T>> {
    Poll::Ready(Err(std::io::Error::other("the proxy broke")))
}

impl AsyncRead for Broken {
    fn poll_read(self: Pin<&mut Self>, _: &mut Context<'_>, _: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        broken()
    }
}

impl AsyncWrite for Broken {
    fn poll_write(self: Pin<&mut Self>, _: &mut Context<'_>, buffer: &[u8]) -> Poll<std::io::Result<usize>> {
        if *self == Broken::Write { broken() } else { Poll::Ready(Ok(buffer.len())) }
    }
    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        if *self == Broken::Flush { broken() } else { Poll::Ready(Ok(())) }
    }
    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

async fn a_proxy_that_breaks_is_an_error_of_the_tunnel() {
    for step in [Broken::Write, Broken::Flush, Broken::Read] {
        let mut transport = proxied();
        transport.dial_context = Some(Arc::new(move |_ctx, _network: String, _address: String| Box::pin(async move { Ok(Box::new(step) as x::Conn) })));
        let error = failure(&transport, "https://tunnelled.test/").await;
        assert!(error.contains("the proxy broke"), "{error}");
    }
}

/// Without credentials the request carries none, plain or through a tunnel.
async fn a_proxy_without_credentials_is_sent_none() {
    let mut transport = proxied();
    transport.dial_context = Some(Arc::new(|_ctx, _network: String, _address: String| {
        let (client, mut server) = tokio::io::duplex(16 << 10);
        tokio::spawn(async move {
            let mut head = [0u8; 1024];
            let length = tokio::io::AsyncReadExt::read(&mut server, &mut head).await.unwrap();
            let text = String::from_utf8_lossy(&head[..length]).to_ascii_lowercase();
            let status = if text.contains("proxy-authorization") { "500 Sent" } else { "403 Forbidden" };
            server.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\n\r\n").as_bytes()).await.unwrap();
        });
        Box::pin(async move { Ok(Box::new(client) as x::Conn) })
    }));
    let request = http::Request::builder().uri("http://plain.test/").body(Bytes::new()).unwrap();
    assert_eq!(transport.round_trip(request).await.unwrap().status(), 403);
    let tunnel = failure(&transport, "https://secure.test/").await;
    assert!(tunnel.contains("403 Forbidden"), "{tunnel}");
}

/// The proxy of the environment has a port nothing listens on.
async fn a_proxy_that_cannot_be_dialed_fails_the_request_and_local_hosts_go_direct(port: u16) {
    let transport = proxied();
    let unreachable = failure(&transport, "http://remote.test/").await;
    assert!(unreachable.to_ascii_lowercase().contains("refused"), "{unreachable}");
    let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let local = server.local_addr().unwrap().port();
    drop(server);
    for host in ["localhost", "127.0.0.1"] {
        let direct = failure(&transport, &format!("http://{host}:{local}/")).await;
        assert!(!direct.contains(&port.to_string()), "{direct}");
    }
}

#[tokio::test]
async fn proxy_edges_child() {
    let Ok(case) = std::env::var(CASE) else { return };
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    // SAFETY: the only test of this process; the variables are read by the transports built below.
    unsafe {
        std::env::set_var("HTTP_PROXY", format!("http://127.0.0.1:{port}"));
        std::env::set_var("HTTPS_PROXY", format!("http://127.0.0.1:{port}"));
    }
    a_proxy_that_cannot_be_dialed_fails_the_request_and_local_hosts_go_direct(port).await;
    a_proxy_that_breaks_is_an_error_of_the_tunnel().await;
    a_proxy_without_credentials_is_sent_none().await;
    println!("checked {case}");
}

#[test]
fn a_proxy_that_is_unusable_or_anonymous() {
    run_child("proxy_edges::proxy_edges_child", "edges");
}
