use super::NetDialer;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

#[tokio::test]
async fn dialing_reports_a_failed_socket_control_callback_before_connecting() {
    let socket = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None).unwrap();
    let local: std::net::SocketAddr = "127.0.0.1:0".parse().unwrap();
    socket.bind(&local.into()).unwrap();
    let address = socket.local_addr().unwrap().as_socket().unwrap().to_string();
    let dialer = NetDialer {
        control: Some(Arc::new(|_, _, _| anyhow::bail!("socket setup failed"))),
        ..Default::default()
    };
    let error = dialer.dial_context(CancellationToken::new(), "tcp", &address).await.err().unwrap();
    assert_eq!(error.to_string(), "socket setup failed");
}
