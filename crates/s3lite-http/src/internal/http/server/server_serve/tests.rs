use super::{drain_within, linger_close, peer_text, rearm_read_deadline, sniff_h2c};
use crate::internal::http::dial_dnscache::Conn;
use crate::internal::http::listener::IdleConn;
use crate::internal::http::server::ConnState;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};

#[test]
fn a_peer_prints_as_reference_prints_it() {
    assert_eq!(peer_text(None), "");
    assert_eq!(peer_text(Some("10.1.2.3:80".parse().unwrap())), "10.1.2.3:80");
    assert_eq!(peer_text(Some("[::ffff:10.1.2.3]:80".parse().unwrap())), "10.1.2.3:80");
    assert_eq!(peer_text(Some("[2001:db8::1]:80".parse().unwrap())), "[2001:db8::1]:80");
}

#[test]
fn only_a_deadline_handle_is_rearmed_and_only_in_the_states_that_change_the_limit() {
    rearm_read_deadline(&5u8, ConnState::StateNew);
    let (ours, _peer) = tokio::io::duplex(8);
    let handle = IdleConn::new(Box::new(ours), Duration::from_secs(1), Duration::from_secs(1)).handle();
    for state in [ConnState::StateNew, ConnState::StateIdle, ConnState::StateActive, ConnState::StateHijacked, ConnState::StateClosed] {
        rearm_read_deadline(&handle, state);
    }
}

struct Failing;

impl AsyncRead for Failing {
    fn poll_read(self: Pin<&mut Self>, _: &mut Context<'_>, _: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Err(std::io::Error::other("read failed")))
    }
}

impl AsyncWrite for Failing {
    fn poll_write(self: Pin<&mut Self>, _: &mut Context<'_>, buffer: &[u8]) -> Poll<std::io::Result<usize>> {
        Poll::Ready(Ok(buffer.len()))
    }
    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

#[tokio::test]
async fn a_plain_connection_is_sniffed_for_the_http2_preface_and_what_was_read_is_put_back() {
    let idle = IdleConn::new(Box::new(Failing), Duration::from_secs(1), Duration::ZERO);
    idle.set_read_deadline_strict(true);
    let connection: Conn = Box::new(idle);
    assert_eq!(sniff_h2c(connection).await.err().unwrap().to_string(), "read failed");
    let preface = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";
    let (ours, mut peer) = tokio::io::duplex(1024);
    peer.write_all(preface).await.unwrap();
    let (mut sniffed, h2c) = sniff_h2c(Box::new(ours)).await.unwrap();
    assert!(h2c);
    let mut again = vec![0u8; preface.len()];
    sniffed.read_exact(&mut again).await.unwrap();
    assert_eq!(again, preface);
    let (ours, mut peer) = tokio::io::duplex(1024);
    peer.write_all(b"GET / HTTP/1.1\r\n").await.unwrap();
    assert!(!sniff_h2c(Box::new(ours)).await.unwrap().1);
    let (ours, peer) = tokio::io::duplex(1024);
    drop(peer);
    assert!(!sniff_h2c(Box::new(ours)).await.unwrap().1, "a connection that ends before it said anything is no http2");
}

#[tokio::test]
async fn a_peer_that_keeps_sending_while_the_connection_lingers_is_read_until_it_ends() {
    let (ours, mut peer) = tokio::io::duplex(1024);
    peer.write_all(b"late bytes").await.unwrap();
    drop(peer);
    linger_close(Box::new(ours)).await;
}

#[tokio::test]
async fn draining_stops_at_the_end_the_limit_a_failure_and_the_time() {
    let mut ended: &[u8] = b"short";
    drain_within(&mut ended, 1 << 20, Duration::from_secs(5)).await;
    assert!(ended.is_empty());
    let (mut endless_writer, mut endless) = tokio::io::duplex(1 << 16);
    let writer = tokio::spawn(async move {
        let chunk = vec![7u8; 1 << 12];
        while endless_writer.write_all(&chunk).await.is_ok() {}
    });
    drain_within(&mut endless, 1 << 14, Duration::from_secs(5)).await; // more than the limit is written: the drain gives up
    drop(endless);
    writer.await.unwrap();
    let mut failing = Failing;
    drain_within(&mut failing, 1 << 20, Duration::from_secs(5)).await;
    let (_silent_writer, mut silent) = tokio::io::duplex(8);
    drain_within(&mut silent, 1 << 20, Duration::from_millis(20)).await;
}
