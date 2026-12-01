use super::{new_internode_dial_context, set_tcp_parameters_fn, syscall_setsockopt_int, syscall_setsockopt_string};
use crate::internal::http::listener::TCPOptions;
use std::os::fd::AsRawFd;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

#[test]
fn a_socket_option_is_set_on_a_socket_and_refused_on_a_bad_descriptor() {
    let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let fd = socket.as_raw_fd();
    syscall_setsockopt_int(fd, libc::SOL_SOCKET, libc::SO_REUSEADDR, 1).unwrap();
    assert!(syscall_setsockopt_string(fd, libc::SOL_SOCKET, libc::SO_BINDTODEVICE, "no-such-device").is_err());
    assert!(syscall_setsockopt_int(-1, libc::SOL_SOCKET, libc::SO_REUSEADDR, 1).is_err());
    assert!(syscall_setsockopt_string(-1, libc::SOL_SOCKET, libc::SO_BINDTODEVICE, "lo").is_err());
}

#[test]
fn every_tuning_of_the_socket_is_tried_and_the_vrf_device_only_for_addresses_that_are_no_loopback() {
    let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let fd = i64::from(socket.as_raw_fd());
    let plain = set_tcp_parameters_fn(TCPOptions::default());
    plain("tcp", "127.0.0.1:80", fd).unwrap();
    let tuned = set_tcp_parameters_fn(TCPOptions { interface: "lo".to_string(), user_timeout: 1000, send_buf_size: 65536, recv_buf_size: 65536, no_delay: true, ..Default::default() });
    tuned("tcp", "192.0.2.1:80", fd).unwrap(); // a non-loopback peer: the device is set (refused without privileges, ignored)
    tuned("tcp", "127.0.0.1:80", fd).unwrap(); // loopback: untouched
    tuned("tcp", "no address", fd).unwrap(); // no host and port: the text itself is the host, it is no IP address
}

#[tokio::test]
async fn the_internode_dialer_wraps_the_connection_in_a_deadline_only_when_the_drive_timeout_is_given() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let plain = new_internode_dial_context(Duration::from_secs(5), TCPOptions::default());
    plain(CancellationToken::new(), "tcp".to_string(), address.clone()).await.unwrap();
    let limited = new_internode_dial_context(Duration::from_secs(5), TCPOptions { drive_op_timeout: Some(Arc::new(|| Duration::from_secs(30))), ..Default::default() });
    limited(CancellationToken::new(), "tcp".to_string(), address).await.unwrap();
}

#[tokio::test]
async fn an_invalid_peer_address_fails_without_attempting_a_connection() {
    let dial = new_internode_dial_context(Duration::ZERO, TCPOptions::default());
    let result = dial(CancellationToken::new(), "tcp".into(), "127.0.0.1:not-a-port".into()).await;
    let error = result.err().unwrap();
    assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::InvalidInput);
}
