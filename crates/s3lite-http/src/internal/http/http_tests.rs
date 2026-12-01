use super::{IdleConn, ResponseStats, TCPOptions, drain_body};
use std::io::ErrorKind;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

#[test]
fn websocket_options_preserve_socket_tuning_and_leave_http_timeouts_behind() {
    let options = TCPOptions {
        user_timeout: 2000,
        send_buf_size: 16384,
        recv_buf_size: 8192,
        interface: "vrf-storage".into(),
        drive_op_timeout: Some(Arc::new(|| Duration::from_secs(10))),
        idle_timeout: Duration::from_secs(2),
        trace: Some(Arc::new(|_| {})),
        ..Default::default()
    };
    let websocket = options.for_websocket();
    assert_eq!(websocket.user_timeout, options.user_timeout);
    assert_eq!(websocket.send_buf_size, options.send_buf_size);
    assert_eq!(websocket.recv_buf_size, options.recv_buf_size);
    assert_eq!(websocket.interface, options.interface);
    assert!(websocket.no_delay);
    assert!(websocket.drive_op_timeout.is_none());
    assert!(websocket.trace.is_none());
    assert_eq!(websocket.idle_timeout, Duration::ZERO);
}

#[test]
fn observed_response_keeps_its_status_and_time_to_first_byte() {
    let elapsed = Duration::from_millis(65);
    let response = ResponseStats::new(206, elapsed);
    assert_eq!(response.status_code(), 206);
    assert_eq!(response.ttfb(), elapsed);
}

#[test]
fn there_is_nothing_to_drain_for_a_response_without_a_body() {
    drain_body(None);
}

#[tokio::test]
async fn read_and_write_timeout_when_the_peer_makes_no_progress() {
    let (stream, mut peer) = tokio::io::duplex(1);
    let mut conn = IdleConn::new(Box::new(stream), Duration::ZERO, Duration::ZERO);
    let timeout = Duration::from_millis(10);
    let handle = conn.handle();
    handle.set_timeouts(timeout, timeout, timeout);
    conn.set_read_deadline_strict(true);
    assert_eq!(conn.read_u8().await.unwrap_err().kind(), ErrorKind::TimedOut);
    conn.write_u8(1).await.unwrap();
    assert_eq!(conn.write_u8(2).await.unwrap_err().kind(), ErrorKind::TimedOut);
    assert_eq!(peer.read_u8().await.unwrap(), 1);

    handle.clear_timeouts();
    assert!(tokio::time::timeout(timeout * 2, conn.read_u8()).await.is_err());
    peer.write_u8(3).await.unwrap();
    assert_eq!(conn.read_u8().await.unwrap(), 3);
}

#[test]
fn ipv6_peer_addresses_use_brackets_and_report_malformed_endpoints() {
    use super::{net_join_host_port, net_split_host_port};

    let endpoint = net_join_host_port("2001:db8::1", "9000");
    assert_eq!(endpoint, "[2001:db8::1]:9000");
    assert_eq!(net_split_host_port(&endpoint).unwrap(), ("2001:db8::1".into(), "9000".into()));
    let bad = [
        ("[2001:db8::1:9000", "missing ']'"),
        ("[2001:db8::1]", "missing port"),
        ("2001:db8::1:9000", "too many colons"),
    ];
    for (endpoint, reason) in bad {
        assert!(net_split_host_port(endpoint).unwrap_err().to_string().contains(reason));
    }
}

#[tokio::test]
async fn wildcard_binding_and_bind_errors_are_reported_in_the_listener_trace() {
    let occupied = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None).unwrap();
    let endpoint: std::net::SocketAddr = "127.0.0.1:0".parse().unwrap();
    occupied.bind(&endpoint.into()).unwrap();
    let blocked = occupied.local_addr().unwrap().as_socket().unwrap().to_string();
    let trace = Arc::new(std::sync::Mutex::new(Vec::new()));
    let messages = trace.clone();
    let options = TCPOptions {
        trace: Some(Arc::new(move |line| messages.lock().unwrap().push(line.to_owned()))),
        ..Default::default()
    };
    let addresses = [blocked, ":0".to_owned()];
    let (listener, errors) = super::new_http_listener(CancellationToken::new(), &addresses, options).await;
    let listener = listener.unwrap();
    assert!(listener.addr().ip().is_unspecified() && listener.addr().port() != 0);
    let error = errors[0].as_ref().unwrap().downcast_ref::<std::io::Error>().unwrap();
    assert_eq!(error.kind(), ErrorKind::AddrInUse);
    assert!(errors[1].is_none());
    assert!(trace.lock().unwrap().last().unwrap().contains("opening 1 listeners"));
    listener.close();
}
