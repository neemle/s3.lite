//! Retry policy, error response decoding and failing transports.
use crate::common::*;
use crate::fake::{Fake, Resp};
use s3lite_s3client::{credentials, is_network_or_host_down, Options};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Arc;

#[tokio::test]
async fn throttling_is_retried_until_it_succeeds() {
    let n = Arc::new(AtomicI32::new(0));
    let n2 = n.clone();
    let fake = Fake::start(move |_| if n2.fetch_add(1, Ordering::SeqCst) < 1 { Resp::error(503, "SlowDown", "slow down") } else { Resp::ok() }).await;
    let test_client = client(&fake);
    assert!(test_client.bucket_exists(&(), "bucket").await.unwrap());
    assert_eq!(fake.count(), 2);
}

#[tokio::test]
async fn client_errors_are_not_retried() {
    let fake = constant(Resp::error(403, "AccessDenied", "denied")).await;
    let test_client_with = client_with(&fake, |item| item.max_retries = 5);
    assert!(test_client_with.bucket_exists(&(), "bucket").await.is_err());
    assert_eq!(fake.count(), 1);
}

#[tokio::test]
async fn dropped_connections_are_retried() {
    let n = Arc::new(AtomicI32::new(0));
    let n2 = n.clone();
    let fake = Fake::start(move |_| if n2.fetch_add(1, Ordering::SeqCst) < 1 { Resp::hang_up() } else { Resp::ok() }).await;
    let test_client = client(&fake);
    assert!(test_client.bucket_exists(&(), "bucket").await.unwrap());
    assert_eq!(fake.count(), 2);
    let dead = constant(Resp::hang_up()).await;
    let error = client_with(&dead, |item| item.max_retries = 2).bucket_exists(&(), "bucket").await.unwrap_err();
    assert_eq!(dead.count(), 2, "{error}");
}

#[tokio::test]
async fn refused_connections_fail_immediately_and_read_as_network_errors() {
    let port = {
        let tcp_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        tcp_listener.local_addr().unwrap().port()
    };
    let test_s3lite_s3client = s3lite_s3client::new(&format!("127.0.0.1:{port}"), Options::<()> { creds: credentials::new_static_v4(AK, SK, ""), region: "us-east-1".into(), max_retries: 5, ..Default::default() }).unwrap();
    let test_now = std::time::Instant::now();
    let error = test_s3lite_s3client.bucket_exists(&(), "bucket").await.unwrap_err();
    assert!(test_now.elapsed() < std::time::Duration::from_secs(3), "no retry sleeps for a refused connection");
    assert!(is_network_or_host_down(&error, false), "{error:#}");
    assert!(is_network_or_host_down(&error, true));
}

fn io_error(kind: std::io::ErrorKind) -> anyhow::Error {
    anyhow::Error::new(std::io::Error::new(kind, "x"))
}

fn assert_io_error_classification() {
    use std::io::ErrorKind::*;
    for kind in [ConnectionRefused, ConnectionReset, ConnectionAborted, NotConnected, BrokenPipe, AddrNotAvailable] {
        assert!(is_network_or_host_down(&io_error(kind), false), "{kind:?}");
    }
    assert!(is_network_or_host_down(&io_error(TimedOut), false));
    assert!(!is_network_or_host_down(&io_error(TimedOut), true), "timeouts are expected");
    assert!(!is_network_or_host_down(&io_error(NotFound), false));
}

fn assert_network_texts() {
    for item in ["dial tcp 1.2.3.4: connection refused", "no such host", "read: connection reset by peer", "write: broken pipe", "network is unreachable", "no route to host", "lookup foo on 1.1.1.1"] {
        assert!(is_network_or_host_down(&anyhow::anyhow!(item), false), "{}", item);
    }
    assert!(is_network_or_host_down(&anyhow::anyhow!("i/o timeout"), false));
    assert!(!is_network_or_host_down(&anyhow::anyhow!("i/o timeout"), true));
    assert!(is_network_or_host_down(&anyhow::anyhow!("operation timed out"), false));
}

fn assert_other_texts() {
    assert!(!is_network_or_host_down(&anyhow::anyhow!("context canceled"), false));
    assert!(!is_network_or_host_down(&anyhow::anyhow!("context deadline exceeded: dial tcp"), false));
    assert!(!is_network_or_host_down(&anyhow::anyhow!("something else"), false));
}

#[test]
fn network_error_classification() {
    assert_io_error_classification();
    assert_network_texts();
    assert_other_texts();
}

#[tokio::test]
async fn no_retries_option_sends_the_request_once() {
    let fake = constant(Resp::error(500, "InternalError", "x")).await;
    let test_client_with = client_with(&fake, |item| item.max_retries = s3lite_s3client::NO_RETRIES);
    assert!(test_client_with.bucket_exists(&(), "bucket").await.is_err());
    assert_eq!(fake.count(), 1);
}
