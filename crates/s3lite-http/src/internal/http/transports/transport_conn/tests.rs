use super::TransportConn;
use hyper_util::client::legacy::connect::Connection;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn conn(via_proxy: bool, negotiated_h2: bool) -> (hyper_util::rt::TokioIo<TransportConn>, tokio::io::DuplexStream) {
    let (inner, peer) = tokio::io::duplex(1024);
    let io = hyper_util::rt::TokioIo::new(Box::new(inner) as crate::internal::http::dial_dnscache::Conn);
    (hyper_util::rt::TokioIo::new(TransportConn { io, via_proxy, negotiated_h2 }), peer)
}

#[tokio::test]
async fn a_connection_reads_writes_flushes_and_says_what_it_negotiated() {
    let (mut tc, mut peer) = conn(true, true);
    tc.write_all(b"ping").await.unwrap();
    tc.flush().await.unwrap();
    let mut seen = [0u8; 4];
    peer.read_exact(&mut seen).await.unwrap();
    assert_eq!(&seen, b"ping");
    peer.write_all(b"pong").await.unwrap();
    tc.read_exact(&mut seen).await.unwrap();
    assert_eq!(&seen, b"pong");
    tc.shutdown().await.unwrap();
    let connected = tc.inner().connected();
    assert!(connected.is_proxied() && connected.is_negotiated_h2());
    let (plain, _peer) = conn(false, false);
    let connected = plain.inner().connected();
    assert!(!connected.is_proxied() && !connected.is_negotiated_h2());
}

#[tokio::test]
async fn a_vectored_write_reaches_the_connection() {
    let (mut tc, mut peer) = conn(false, false);
    let _ = tokio::io::AsyncWrite::is_write_vectored(&tc);
    let written = tc.write_vectored(&[std::io::IoSlice::new(b"ab"), std::io::IoSlice::new(b"cd")]).await.unwrap();
    tc.shutdown().await.unwrap();
    let mut seen = Vec::new();
    peer.read_to_end(&mut seen).await.unwrap();
    assert_eq!(seen.len(), written);
}
