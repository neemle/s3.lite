//! Listeners (multi-address accept, idle timeouts, close) and dialers (host:port helpers, DNS-cache dialing,
//! internode dial context) on the loopback interface.
use anyhow::anyhow;
use futures::FutureExt;
use s3lite_http::internal::http as x;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

async fn listen(addrs: &[&str]) -> (Option<Arc<x::HttpListener>>, Vec<Option<anyhow::Error>>) {
    let addrs: Vec<String> = addrs.iter().map(std::string::ToString::to_string).collect();
    x::new_http_listener(CancellationToken::new(), &addrs, x::TCPOptions::default()).await
}

#[tokio::test]
async fn a_listener_serves_several_addresses_and_reports_them() {
    let (l, errs) = listen(&["127.0.0.1:0", "127.0.0.1:0"]).await;
    let l = l.unwrap();
    assert!(errs.iter().all(std::option::Option::is_none));
    let addrs = l.addrs();
    assert_eq!(addrs.len(), 2);
    assert_ne!(addrs[0].port(), addrs[1].port());
    let one = l.addr();
    assert!(one.ip().is_unspecified(), "several listeners are reported as the wildcard address");
    assert_eq!(one.port(), addrs[0].port());
}

#[tokio::test]
async fn a_single_address_listener_reports_that_address() {
    let (l, _) = listen(&["127.0.0.1:0"]).await;
    let l = l.unwrap();
    assert_eq!(l.addr(), l.addrs()[0]);
    assert!(l.addr().ip().is_loopback());
}

#[tokio::test]
async fn accepted_connections_carry_both_ends_and_move_data() {
    let (l, _) = listen(&["127.0.0.1:0"]).await;
    let l = l.unwrap();
    let address = l.addr();
    let mut client = tokio::net::TcpStream::connect(address).await.unwrap();
    let accepted = l.accept_conn().await.unwrap();
    assert_eq!(accepted.remote, Some(client.local_addr().unwrap()));
    assert_eq!(accepted.local, Some(address));
    let mut connection = accepted.conn;
    client.write_all(b"ping").await.unwrap();
    let mut buffer = [0u8; 4];
    connection.read_exact(&mut buffer).await.unwrap();
    assert_eq!(&buffer, b"ping");
    connection.write_all(b"pong").await.unwrap();
    client.read_exact(&mut buffer).await.unwrap();
    assert_eq!(&buffer, b"pong");
}

#[tokio::test]
async fn connections_to_any_of_the_addresses_are_accepted() {
    let (l, _) = listen(&["127.0.0.1:0", "127.0.0.1:0"]).await;
    let l = l.unwrap();
    for a in l.addrs() {
        let _c = tokio::net::TcpStream::connect(a).await.unwrap();
        let acc = l.accept_conn().await.unwrap();
        assert_eq!(acc.local, Some(a));
    }
}

#[tokio::test]
async fn an_address_that_cannot_be_bound_is_an_error_at_its_index() {
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let taken_addr = taken.local_addr().unwrap().to_string();
    let (l, errs) = listen(&[&taken_addr, "127.0.0.1:0"]).await;
    assert!(l.is_some());
    assert!(errs[0].is_some() && errs[1].is_none());
}

#[tokio::test]
async fn without_a_usable_address_there_is_no_listener() {
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let (l, errs) = listen(&[&taken.local_addr().unwrap().to_string()]).await;
    assert!(l.is_none());
    assert_eq!(errs.len(), 1);
    assert!(errs[0].is_some());
}

#[tokio::test]
async fn the_trace_callback_sees_every_listener_that_was_added() {
    let lines = Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
    let sink = lines.clone();
    let options = x::TCPOptions { trace: Some(Arc::new(move |m: &str| sink.lock().push(m.to_string()))), ..Default::default() };
    let (l, _) = x::new_http_listener(CancellationToken::new(), &["127.0.0.1:0".to_string()], options).await;
    let l = l.unwrap();
    let got = lines.lock().clone();
    assert_eq!(got.len(), 2, "{got:?}");
    assert_eq!(got[0], format!("adding listener to {}", l.addr()));
    assert_eq!(got[1], "opening 1 listeners");
}

#[tokio::test]
async fn closing_the_listener_stops_accept_and_refuses_new_connections() {
    let (l, _) = listen(&["127.0.0.1:0"]).await;
    let l = l.unwrap();
    let address = l.addr();
    l.close().unwrap();
    assert_eq!(l.accept_conn().await.err().unwrap().to_string(), "invalid argument");
    let until = Instant::now() + Duration::from_secs(5);
    while tokio::net::TcpStream::connect(address).await.is_ok() {
        assert!(Instant::now() < until, "the port still accepts connections after Close");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(l.addr(), address, "the address stays readable after Close");
}

#[tokio::test]
async fn cancelling_the_parent_context_ends_accepting() {
    let ctx = CancellationToken::new();
    let (l, _) = x::new_http_listener(ctx.clone(), &["127.0.0.1:0".to_string()], x::TCPOptions::default()).await;
    let l = l.unwrap();
    let waiter = tokio::spawn({
        let l = l.clone();
        async move { l.accept_conn().await.err().map(|e| e.to_string()) }
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    ctx.cancel();
    let r = tokio::time::timeout(Duration::from_secs(5), waiter).await.expect("accept did not wake up").unwrap();
    assert_eq!(r.as_deref(), Some("invalid argument"));
}

#[test]
fn websocket_options_keep_the_socket_tuning_and_force_no_delay() {
    let o = x::TCPOptions {
        user_timeout: 10_000,
        send_buf_size: 1 << 16,
        recv_buf_size: 1 << 15,
        interface: "eth9".into(),
        idle_timeout: Duration::from_secs(5),
        no_delay: false,
        ..Default::default()
    };
    let w = o.for_websocket();
    assert_eq!((w.user_timeout, w.send_buf_size, w.recv_buf_size), (10_000, 1 << 16, 1 << 15));
    assert_eq!(w.interface, "eth9");
    assert!(w.no_delay);
    assert_eq!(w.idle_timeout, Duration::ZERO, "idle timeouts do not apply to websocket connections");
}

// ---------------------------------------------------------------------------------------------------------------
// idle connections
// ---------------------------------------------------------------------------------------------------------------

async fn tcp_pair() -> (tokio::net::TcpStream, tokio::net::TcpStream) {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let c = tokio::net::TcpStream::connect(l.local_addr().unwrap()).await.unwrap();
    let (s, _) = l.accept().await.unwrap();
    (c, s)
}

#[tokio::test]
async fn a_silent_peer_times_a_read_out_with_the_go_error_text() {
    let (client, _server) = tcp_pair().await;
    let mut c = x::IdleConn::new(Box::new(client), Duration::from_millis(150), Duration::ZERO);
    let e = c.read(&mut [0u8; 1]).await.unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::TimedOut);
    assert_eq!(e.to_string(), "i/o timeout");
}

#[tokio::test]
async fn data_arriving_in_time_is_read_without_error() {
    let (client, mut server) = tcp_pair().await;
    let mut c = x::IdleConn::new(Box::new(client), Duration::from_millis(500), Duration::ZERO);
    server.write_all(b"x").await.unwrap();
    assert_eq!(c.read(&mut [0u8; 1]).await.unwrap(), 1);
}

#[tokio::test]
async fn clearing_the_timeouts_lets_a_read_wait_indefinitely() {
    let (client, _server) = tcp_pair().await;
    let c = x::IdleConn::new(Box::new(client), Duration::from_millis(100), Duration::ZERO);
    c.handle().clear_timeouts();
    let mut c = c;
    let r = tokio::time::timeout(Duration::from_millis(400), c.read(&mut [0u8; 1])).await;
    assert!(r.is_err(), "the read ended although the timeouts were cleared: {r:?}");
}

#[tokio::test]
async fn the_rolling_read_limit_applies_when_not_strict_and_can_be_changed() {
    let (client, _server) = tcp_pair().await;
    let mut c = x::IdleConn::new(Box::new(client), Duration::from_secs(60), Duration::ZERO);
    let h = c.handle();
    h.set_read_deadline_strict(false);
    h.set_timeouts(Duration::from_secs(60), Duration::from_millis(120), Duration::ZERO);
    let e = tokio::time::timeout(Duration::from_secs(5), c.read(&mut [0u8; 1])).await.expect("limit not applied").unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::TimedOut);
}

// ---------------------------------------------------------------------------------------------------------------
// ports and dialing
// ---------------------------------------------------------------------------------------------------------------

#[test]
fn a_port_in_use_is_reported_unavailable_and_a_free_one_is_not() {
    let busy = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = busy.local_addr().unwrap().port().to_string();
    assert!(x::check_port_availability("127.0.0.1", &port, x::TCPOptions::default()).is_err());
    drop(busy);
    assert!(x::check_port_availability("127.0.0.1", &port, x::TCPOptions::default()).is_ok());
}

#[test]
fn host_port_helpers_follow_net_package_rules() {
    assert_eq!(x::net_split_host_port("example.com:9000").unwrap(), ("example.com".to_string(), "9000".to_string()));
    assert_eq!(x::net_split_host_port("[::1]:80").unwrap(), ("::1".to_string(), "80".to_string()));
    assert_eq!(x::net_split_host_port(":9000").unwrap(), (String::new(), "9000".to_string()));
    for bad in ["example.com", "::1:80", "[::1", "[::1]80"] {
        assert!(x::net_split_host_port(bad).is_err(), "{bad}");
    }
    assert_eq!(x::net_join_host_port("example.com", "9000"), "example.com:9000");
    assert_eq!(x::net_join_host_port("::1", "80"), "[::1]:80");
}

fn lookup(ips: &'static [&'static str]) -> x::LookupHost {
    Arc::new(move |_ctx, _host| async move { Ok(ips.iter().map(std::string::ToString::to_string).collect()) }.boxed())
}

fn base_dialer(log: Arc<parking_lot::Mutex<Vec<String>>>, ok_for: &'static str) -> x::DialContext {
    Arc::new(move |_ctx, _net, address: String| {
        let log = log.clone();
        async move {
            log.lock().push(address.clone());
            if address.starts_with(ok_for) {
                let (a, _b) = tokio::io::duplex(64);
                Ok(Box::new(a) as x::Conn)
            } else {
                Err(anyhow!("dial {address}: refused"))
            }
        }
        .boxed()
    })
}

#[tokio::test]
async fn names_are_resolved_through_the_lookup_and_ips_are_tried_in_order_until_one_connects() {
    let log = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let dial = x::dial_context_with_lookup_host(Some(lookup(&["10.0.0.1", "10.0.0.2", "10.0.0.3"])), Some(base_dialer(log.clone(), "10.0.0.2")));
    dial(CancellationToken::new(), "tcp".into(), "node.example:9000".into()).await.unwrap();
    assert_eq!(*log.lock(), vec!["10.0.0.1:9000".to_string(), "10.0.0.2:9000".to_string()], "stops at the first success");
}

#[tokio::test]
async fn when_every_address_fails_the_last_error_is_returned() {
    let log = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let dial = x::dial_context_with_lookup_host(Some(lookup(&["10.0.0.1", "10.0.0.2"])), Some(base_dialer(log.clone(), "none")));
    let e = dial(CancellationToken::new(), "tcp".into(), "node.example:9000".into()).await.err().unwrap();
    assert_eq!(e.to_string(), "dial 10.0.0.2:9000: refused");
    assert_eq!(log.lock().len(), 2);
}

#[tokio::test]
async fn an_empty_lookup_result_is_an_error_not_a_hang() {
    let log = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let dial = x::dial_context_with_lookup_host(Some(lookup(&[])), Some(base_dialer(log.clone(), "")));
    let e = dial(CancellationToken::new(), "tcp".into(), "node.example:9000".into()).await.err().unwrap();
    assert_eq!(e.to_string(), "no addresses to dial");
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
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let dial = x::dial_context_with_lookup_host(Some(lookup(&["127.0.0.1"])), None);
    let mut c = dial(CancellationToken::new(), "tcp".into(), format!("anything.example:{port}")).await.unwrap();
    let (mut s, _) = l.accept().await.unwrap();
    c.write_all(b"hi").await.unwrap();
    let mut b = [0u8; 2];
    s.read_exact(&mut b).await.unwrap();
    assert_eq!(&b, b"hi");
}

#[tokio::test]
async fn dialing_a_closed_port_fails_and_a_cancelled_context_aborts() {
    let dead = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap()
    };
    let d = x::NetDialer { timeout: Duration::from_secs(5), ..Default::default() };
    assert!(d.dial_context(CancellationToken::new(), "tcp", &dead.to_string()).await.is_err());
    let ctx = CancellationToken::new();
    ctx.cancel();
    let e = d.dial_context(ctx, "tcp", &dead.to_string()).await.err().unwrap();
    assert!(e.to_string().contains("canceled") || e.to_string().contains("refused") || e.to_string().contains("Connection"), "{e}");
}

#[tokio::test]
async fn the_internode_dialer_connects_and_applies_the_drive_timeout_to_reads() {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = l.local_addr().unwrap().to_string();
    let options = x::TCPOptions { drive_op_timeout: Some(Arc::new(|| Duration::from_millis(150))), no_delay: true, ..Default::default() };
    let dial = x::new_internode_dial_context(Duration::from_secs(5), options);
    let mut c = dial(CancellationToken::new(), "tcp".into(), address).await.unwrap();
    let (_peer, _) = l.accept().await.unwrap();
    let e = c.read(&mut [0u8; 1]).await.unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::TimedOut, "a silent drive peer must not block a read forever");
}

#[tokio::test]
async fn the_internode_dialer_reports_a_refused_connection() {
    let dead = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().to_string()
    };
    let dial = x::new_internode_dial_context(Duration::from_secs(5), x::TCPOptions::default());
    assert!(dial(CancellationToken::new(), "tcp".into(), dead).await.is_err());
}
