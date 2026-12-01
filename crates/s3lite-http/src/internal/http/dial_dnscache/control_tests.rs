use super::{Conn, LookupHost, NetDialer, dial_context_with_lookup_host, net_default_resolver_lookup_host};
use std::future::pending;
use std::io;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

#[tokio::test]
async fn dialing_reports_a_failed_socket_control_callback_before_connecting() {
    let socket = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None).unwrap();
    let local: std::net::SocketAddr = "127.0.0.1:0".parse().unwrap();
    socket.bind(&local.into()).unwrap();
    let address = socket.local_addr().unwrap().as_socket().unwrap().to_string();
    let dialer =
        NetDialer { control: Some(Arc::new(|_, _, _| anyhow::bail!("socket setup failed"))), ..Default::default() };
    let error = dialer.dial_context(CancellationToken::new(), "tcp", &address).await.err().unwrap();
    assert_eq!(error.to_string(), "socket setup failed");
}

#[tokio::test]
async fn dialing_handles_a_pending_connection_with_a_deadline_or_cancellation() {
    let address = "192.0.2.30:9000";
    let dialer = NetDialer { timeout: Duration::from_millis(10), ..Default::default() };
    let mut waiting = std::pin::pin!(pending::<anyhow::Result<Conn>>());
    let error = dialer.wait_for_dial(CancellationToken::new(), address, waiting.as_mut()).await.err().unwrap();
    assert_eq!(error.to_string(), format!("dial tcp {address}: i/o timeout"));

    let cancel = CancellationToken::new();
    cancel.cancel();
    let mut waiting = std::pin::pin!(pending::<anyhow::Result<Conn>>());
    let error = NetDialer::default().wait_for_dial(cancel, address, waiting.as_mut()).await.err().unwrap();
    assert_eq!(error.to_string(), "operation was canceled");
}

#[tokio::test]
async fn a_socket_allocation_error_aborts_that_attempt_without_calling_the_controller() {
    let addr = "192.0.2.30:9000";
    let kind = io::ErrorKind::PermissionDenied;
    let dialer =
        NetDialer { control: Some(Arc::new(|_, _, _| panic!("the socket was not allocated"))), ..Default::default() };
    let error = dialer.dial_socket(Err(io::Error::from(kind)), addr.parse().unwrap(), "tcp", addr).await.unwrap_err();
    assert_eq!(error.downcast_ref::<io::Error>().unwrap().kind(), kind);
}

#[tokio::test]
async fn failed_or_empty_dns_lookups_leave_the_dialer_without_a_peer() {
    let resolvers: [(LookupHost, &str); 2] = [
        (Arc::new(|_, _| Box::pin(async { Err(anyhow::anyhow!("name lookup failed")) })), "name lookup failed"),
        (Arc::new(|_, _| Box::pin(async { Ok(Vec::new()) })), "no addresses to dial"),
    ];
    let forbidden = Arc::new(|_, _, _| -> futures::future::BoxFuture<'static, anyhow::Result<Conn>> {
        panic!("DNS produced no destination")
    });
    for (lookup, expected) in resolvers {
        let dial = dial_context_with_lookup_host(Some(lookup), Some(forbidden.clone()));
        let error = dial(CancellationToken::new(), "tcp".into(), "node1.example:9000".into()).await.err().unwrap();
        assert_eq!(error.to_string(), expected);
    }
    let dial = dial_context_with_lookup_host(None, Some(forbidden));
    let error = dial(CancellationToken::new(), "tcp".into(), "node1.example".into()).await.err().unwrap();
    assert!(error.to_string().contains("missing port"));
    assert!(net_default_resolver_lookup_host(CancellationToken::new(), "invalid\0host".into()).await.is_err());
}
