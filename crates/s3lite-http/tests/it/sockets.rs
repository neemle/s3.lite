//! The socket helpers on loopback: the port check, the dialers with their options and time limits, the accepted
//! connection's write limit and the header helpers the handlers read.
use s3lite_http::internal::http as x;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

#[test]
fn the_port_check_binds_and_releases_the_port() {
    let port = free_port().to_string();
    x::check_port_availability("127.0.0.1", &port, x::TCPOptions::default()).expect("a free port");
    x::check_port_availability("", &port, x::TCPOptions::default()).expect("the wildcard address is the one of an empty host");
    let held = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
    let busy = held.local_addr().unwrap().port().to_string();
    // SO_REUSEADDR does not allow a second listener on a port that is listening
    assert!(x::check_port_availability("0.0.0.0", &busy, x::TCPOptions::default()).is_err());
    assert!(x::check_port_availability("no-such-host.invalid", &port, x::TCPOptions::default()).is_err());
    let options = x::TCPOptions { interface: "lo".to_string(), ..Default::default() };
    x::check_port_availability("127.0.0.1", &port, options).expect("an interface the server may not bind to is ignored");
}

#[test]
fn draining_nothing_is_fine() {
    x::drain_body(None);
}

#[test]
fn neutral_request_headers_are_copied_to_their_upstream_names() {
    let mut headers = http::HeaderMap::new();
    headers.insert("x-s3lite-force-delete", "true".parse().unwrap());
    x::alias_request_headers(&mut headers);
    assert_eq!(headers[x::SRV_FORCE_DELETE.get()], "true");
    assert_eq!(headers["x-s3lite-force-delete"], "true", "the neutral header stays");
    let mut none = http::HeaderMap::new();
    x::alias_request_headers(&mut none);
    assert!(none.is_empty());
}

#[test]
fn reference_maps_keep_every_value_under_the_canonical_name() {
    use x::hdr;
    let mut headers = http::HeaderMap::new();
    hdr::add(&mut headers, "x-amz-meta-key", "one");
    hdr::add(&mut headers, "X-Amz-Meta-Key", "two");
    hdr::set(&mut headers, "content-type", "text/plain");
    hdr::set(&mut headers, "x-broken", "a\nb");
    assert!(!headers.contains_key("x-broken"), "a value HTTP cannot carry is left out");
    let mut map = hdr::wire_map(&headers);
    assert_eq!(hdr::wire_get(&map, "x-amz-meta-key"), "one");
    assert_eq!(hdr::wire_values(&map, "X-AMZ-META-KEY").unwrap(), &vec!["one".to_string(), "two".to_string()]);
    assert!(hdr::wire_has(&map, "Content-Type"));
    hdr::wire_remove(&mut map, "content-type");
    assert!(!hdr::wire_has(&map, "Content-Type"));
    assert_eq!(hdr::wire_get(&map, "content-type"), "");
    assert!(hdr::wire_values(&map, "content-type").is_none());
}

async fn listener() -> (tokio::net::TcpListener, String) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    (listener, address)
}

#[tokio::test]
async fn a_dialer_without_a_time_limit_connects_and_one_with_a_tiny_limit_times_out() {
    let (listener, address) = listener().await;
    let plain = x::NetDialer::default();
    let mut connection = plain.dial_context(CancellationToken::new(), "tcp", &address).await.expect("connects");
    let (mut accepted, _) = listener.accept().await.unwrap();
    connection.write_all(b"hi").await.unwrap();
    let mut buffer = [0u8; 2];
    accepted.read_exact(&mut buffer).await.unwrap();
    assert_eq!(&buffer, b"hi");

    // a listener whose queue is full leaves the next connection attempt unanswered: the dial runs into its limit
    let full = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None).unwrap();
    full.bind(&"127.0.0.1:0".parse::<std::net::SocketAddr>().unwrap().into()).unwrap();
    full.listen(0).unwrap();
    let busy = full.local_addr().unwrap().as_socket().unwrap();
    let _queued: Vec<_> = (0..4).filter_map(|_| std::net::TcpStream::connect_timeout(&busy, Duration::from_millis(100)).ok()).collect();
    let hurried = x::NetDialer { timeout: Duration::from_millis(100), keep_alive: Duration::from_secs(30), control: None };
    let error = hurried.dial_context(CancellationToken::new(), "tcp", &busy.to_string()).await.err().expect("times out");
    assert!(error.to_string().contains("i/o timeout"), "{error}");
}

#[tokio::test]
async fn the_default_lookup_resolves_names_through_the_system() {
    let (listener, address) = listener().await;
    let port = address.rsplit(':').next().unwrap().to_string();
    let dial = x::dial_context_with_lookup_host(None, None);
    let connection = dial(CancellationToken::new(), "tcp".to_string(), format!("localhost:{port}")).await;
    assert!(connection.is_ok(), "{:?}", connection.err());
    let _ = listener.accept().await.unwrap();
    let missing = dial(CancellationToken::new(), "tcp".to_string(), "no-port-here".to_string()).await;
    assert!(missing.is_err(), "an address without a port is refused before any lookup");
}

#[tokio::test]
async fn the_internode_dialer_applies_every_socket_option() {
    let (listener, address) = listener().await;
    let options = x::TCPOptions {
        user_timeout: 5000,
        send_buf_size: 64 * 1024,
        recv_buf_size: 64 * 1024,
        no_delay: true,
        interface: "lo".to_string(),
        ..Default::default()
    };
    let dial = x::new_internode_dial_context(Duration::from_secs(5), options.clone());
    let connection = dial(CancellationToken::new(), "tcp".to_string(), address).await;
    assert!(connection.is_ok(), "{:?}", connection.err());
    let _ = listener.accept().await.unwrap();
    // a destination off the loopback interface binds the connection to the interface of the options before it connects
    let dial = x::new_internode_dial_context(Duration::from_millis(300), options);
    assert!(dial(CancellationToken::new(), "tcp".to_string(), "10.255.255.1:9".to_string()).await.is_err());
}

#[tokio::test]
async fn a_listener_given_only_a_port_binds_the_wildcard_address() {
    let (listener, errors) = x::new_http_listener(CancellationToken::new(), &[":0".to_string()], x::TCPOptions::default()).await;
    let listener = listener.expect("a listener");
    assert!(errors.iter().all(Option::is_none));
    assert_ne!(listener.addr().port(), 0);
    let (nothing, errors) = x::new_http_listener(CancellationToken::new(), &["no-such-host.invalid:0".to_string()], x::TCPOptions::default()).await;
    assert!(nothing.is_none() && errors[0].is_some());
}

#[tokio::test]
async fn a_peer_that_never_reads_times_a_write_out_and_a_reset_ends_a_read_with_an_error() {
    let (listener, errors) = x::new_http_listener(CancellationToken::new(), &["127.0.0.1:0".to_string()], x::TCPOptions::default()).await;
    assert!(errors[0].is_none());
    let listener = listener.unwrap();
    let address = listener.addr();

    let silent = tokio::net::TcpStream::connect(address).await.unwrap();
    let mut accepted = listener.accept_conn().await.unwrap();
    accepted.idle.set_timeouts(Duration::from_secs(30), Duration::from_secs(30), Duration::from_millis(200));
    let started = std::time::Instant::now();
    let written = accepted.conn.write_all(&vec![7u8; 256 << 20]).await;
    let error = written.expect_err("the peer never reads");
    assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
    assert!(started.elapsed() < Duration::from_secs(20));
    drop(silent);

    let abrupt = tokio::net::TcpStream::connect(address).await.unwrap();
    let mut second = listener.accept_conn().await.unwrap();
    second.idle.set_read_deadline_strict(true);
    socket2::SockRef::from(&abrupt).set_linger(Some(Duration::ZERO)).unwrap();
    drop(abrupt);
    let mut buffer = [0u8; 8];
    let reset = second.conn.read(&mut buffer).await;
    assert!(reset.is_err(), "a reset connection fails the read: {reset:?}");
}
