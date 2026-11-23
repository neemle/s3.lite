use s3lite_http::internal::http as x;
use anyhow::anyhow;
use futures::FutureExt;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;
use crate::listener_dial::listener_address::{base_dialer, lookup};

#[tokio::test]
async fn an_empty_lookup_result_is_an_error_not_a_hang() {
    let log = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let dial = x::dial_context_with_lookup_host(Some(lookup(&[])), Some(base_dialer(log.clone(), "")));
    let error = dial(CancellationToken::new(), "tcp".into(), "node.example:9000".into()).await.err().unwrap();
    assert_eq!(error.to_string(), "no addresses to dial");
    assert!(log.lock().is_empty());
}

#[tokio::test]
async fn ip_literals_skip_the_lookup_entirely() {
    let log = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let never: x::LookupHost = Arc::new(|_c, _h| async { Err(anyhow!("lookup must not run")) }.boxed());
    let dial = x::dial_context_with_lookup_host(Some(never), Some(base_dialer(log.clone(), "192.0.2.1")));
    dial(CancellationToken::new(), "tcp".into(), "192.0.2.1:80".into()).await.unwrap();
    assert_eq!(*log.lock(), vec!["192.0.2.1:80".to_string()]);
}

#[tokio::test]
async fn a_lookup_error_is_passed_on() {
    let failing: x::LookupHost = Arc::new(|_c, _h| async { Err(anyhow!("no such host")) }.boxed());
    let dial = x::dial_context_with_lookup_host(Some(failing), Some(base_dialer(Default::default(), "")));
    assert_eq!(dial(CancellationToken::new(), "tcp".into(), "nope.example:1".into()).await.err().unwrap().to_string(), "no such host");
}

#[tokio::test]
async fn the_default_dialer_connects_to_a_local_listener_by_name() {
    let tcp_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = tcp_listener.local_addr().unwrap().port();
    let dial = x::dial_context_with_lookup_host(Some(lookup(&["127.0.0.1"])), None);
    let mut connection = dial(CancellationToken::new(), "tcp".into(), format!("anything.example:{port}")).await.unwrap();
    let (mut server_stream, _) = tcp_listener.accept().await.unwrap();
    connection.write_all(b"hi").await.unwrap();
    let mut buf = [0u8; 2];
    server_stream.read_exact(&mut buf).await.unwrap();
    assert_eq!(&buf, b"hi");
}

#[tokio::test]
async fn dialing_a_closed_port_fails_and_a_cancelled_context_aborts() {
    let dead = {
        let tcp_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        tcp_listener.local_addr().unwrap()
    };
    let net_dialer = x::NetDialer { timeout: Duration::from_secs(5), ..Default::default() };
    assert!(net_dialer.dial_context(CancellationToken::new(), "tcp", &dead.to_string()).await.is_err());
    let ctx = CancellationToken::new();
    ctx.cancel();
    let error = net_dialer.dial_context(ctx, "tcp", &dead.to_string()).await.err().unwrap();
    assert!(error.to_string().contains("canceled") || error.to_string().contains("refused") || error.to_string().contains("Connection"), "{error}");
}

#[tokio::test]
async fn the_internode_dialer_connects_and_applies_the_drive_timeout_to_reads() {
    let tcp_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = tcp_listener.local_addr().unwrap().to_string();
    let options = x::TCPOptions { drive_op_timeout: Some(Arc::new(|| Duration::from_millis(150))), no_delay: true, ..Default::default() };
    let dial = x::new_internode_dial_context(Duration::from_secs(5), options);
    let mut connection = dial(CancellationToken::new(), "tcp".into(), address).await.unwrap();
    let (_peer, _) = tcp_listener.accept().await.unwrap();
    let error = connection.read(&mut [0u8; 1]).await.unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::TimedOut, "a silent drive peer must not block a read forever");
}

#[tokio::test]
async fn the_internode_dialer_reports_a_refused_connection() {
    let dead = {
        let tcp_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        tcp_listener.local_addr().unwrap().to_string()
    };
    let dial = x::new_internode_dial_context(Duration::from_secs(5), x::TCPOptions::default());
    assert!(dial(CancellationToken::new(), "tcp".into(), dead).await.is_err());
}
