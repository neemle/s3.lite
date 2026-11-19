//! `http::Server` end to end over TCP on 127.0.0.1 with ephemeral ports: routing into the handler, keep-alive,
//! the in-flight counter, shutdown semantics, listen errors, header limits and connection state callbacks.
use crate::common::{app, get, get_raw, header_of, parse_reply, peer_of, read_reply, reply, serve};
use s3lite_ctx::Ctx;
use s3lite_http::internal::http as xhttp;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn echo_handler() -> axum::Router {
    app(|request| async move {
        match request.uri().path() {
            "/created" => {
                let mut response = reply(201, "made");
                response.headers_mut().insert("x-test", "1".parse().unwrap());
                response
            }
            "/echo" => {
                let remote_ok = peer_of(&request).starts_with("127.0.0.1:");
                let line = format!("{} {} in={} remote_ok={}", request.method(), request.uri().path(), header_of(&request, "x-in"), remote_ok);
                reply(200, &line)
            }
            _ => reply(404, "no"),
        }
    })
}

#[tokio::test]
async fn the_handler_answer_reaches_the_client_with_status_headers_and_body() {
    let (_srv, address) = serve(echo_handler()).await;
    let response = get(address, "/created").await;
    assert_eq!(response.status, 201);
    assert_eq!(response.header("x-test"), Some("1"));
    assert_eq!(response.text(), "made");
}

#[tokio::test]
async fn the_handler_sees_method_path_headers_and_the_peer_address() {
    let (_srv, address) = serve(echo_handler()).await;
    let mut tcp_stream = tokio::net::TcpStream::connect(address).await.unwrap();
    tcp_stream.write_all(b"GET /echo HTTP/1.1\r\nHost: h\r\nX-In: abc\r\nConnection: close\r\n\r\n").await.unwrap();
    let reply = read_reply(&mut tcp_stream).await;
    assert_eq!(reply.text(), "GET /echo in=abc remote_ok=true");
}

#[tokio::test]
async fn a_connection_is_reused_for_several_requests() {
    let (_srv, address) = serve(echo_handler()).await;
    let mut tcp_stream = tokio::net::TcpStream::connect(address).await.unwrap();
    for i in 0..3 {
        tcp_stream.write_all(format!("GET /echo HTTP/1.1\r\nHost: h\r\nX-In: {i}\r\n\r\n").as_bytes()).await.unwrap();
        let reply = read_reply(&mut tcp_stream).await;
        assert_eq!(reply.status, 200);
        assert_eq!(reply.text(), format!("GET /echo in={i} remote_ok=true"));
    }
}

#[tokio::test]
async fn an_unknown_path_is_answered_by_the_handler_not_the_server() {
    let (_srv, address) = serve(echo_handler()).await;
    let response = get(address, "/nothing").await;
    assert_eq!((response.status, response.text().as_str()), (404, "no"));
}

#[tokio::test]
async fn the_in_flight_counter_follows_the_requests_being_served() {
    let gate = Arc::new(tokio::sync::Notify::new());
    let entered = Arc::new(AtomicUsize::new(0));
    let (gate_clone, entered_clone) = (gate.clone(), entered.clone());
    let router = app(move |_req| {
        let (gate_clone, entered_clone) = (gate_clone.clone(), entered_clone.clone());
        async move {
            entered_clone.fetch_add(1, Ordering::SeqCst);
            gate_clone.notified().await;
            reply(200, "done")
        }
    });
    let (server, address) = serve(router).await;
    assert_eq!(server.get_request_count(), 0);
    let calls: Vec<_> = (0..3).map(|_| tokio::spawn(async move { get(address, "/slow").await })).collect();
    wait_until(|| entered.load(Ordering::SeqCst) == 3).await;
    assert_eq!(server.get_request_count(), 3);
    for _ in 0..3 {
        gate.notify_one();
    }
    for call in calls {
        assert_eq!(call.await.unwrap().text(), "done");
    }
    wait_until(|| server.get_request_count() == 0).await;
}

async fn wait_until(mut cond: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(10);
    while !cond() {
        assert!(Instant::now() < until, "condition not reached in time");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn shutdown_answers_503_with_retry_after_on_existing_connections() {
    let (server, address) = serve(echo_handler()).await;
    let mut tcp_stream = tokio::net::TcpStream::connect(address).await.unwrap();
    tcp_stream.write_all(b"GET /echo HTTP/1.1\r\nHost: h\r\n\r\n").await.unwrap();
    assert_eq!(read_reply(&mut tcp_stream).await.status, 200);

    server.shutdown().unwrap();

    tcp_stream.write_all(b"GET /echo HTTP/1.1\r\nHost: h\r\n\r\n").await.unwrap();
    let mut all = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(5), tcp_stream.read_to_end(&mut all)).await;
    let reply = parse_reply(&all);
    assert_eq!(reply.status, 503);
    assert_eq!(reply.header("retry-after"), Some("60"));
    assert_eq!(reply.header("connection"), Some("close"));
    assert_eq!(reply.text(), "http: Server closed");
}

#[tokio::test]
async fn shutdown_stops_accepting_new_connections() {
    let (server, address) = serve(echo_handler()).await;
    assert_eq!(get(address, "/echo").await.status, 200);
    server.shutdown().unwrap();
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        match tokio::net::TcpStream::connect(address).await {
            Err(_) => break,
            Ok(mut stream) => {
                // a connection that slipped in before the close is served the 503 or dropped, never a 200
                let _ = stream.write_all(b"GET /echo HTTP/1.1\r\nHost: h\r\nConnection: close\r\n\r\n").await;
                let mut out = Vec::new();
                let _ = tokio::time::timeout(Duration::from_millis(500), stream.read_to_end(&mut out)).await;
                assert!(!String::from_utf8_lossy(&out).starts_with("HTTP/1.1 200"), "served after shutdown");
            }
        }
        assert!(Instant::now() < until, "the listener is still open after Shutdown");
    }
}

#[tokio::test]
async fn shutdown_twice_and_shutdown_before_init_report_server_closed() {
    let never_started = xhttp::new_server(vec!["127.0.0.1:0".into()]);
    assert_eq!(never_started.shutdown().unwrap_err().to_string(), "http: Server closed");

    let (server, _addr) = serve(echo_handler()).await;
    server.shutdown().unwrap();
    assert_eq!(server.shutdown().unwrap_err().to_string(), "http: Server closed");
}

#[tokio::test]
async fn an_address_that_cannot_be_bound_is_reported_but_the_others_are_served() {
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let taken_addr = taken.local_addr().unwrap().to_string();
    let mut server = xhttp::new_server(vec![taken_addr.clone(), "127.0.0.1:0".into()]);
    server.use_fallback(echo_handler());
    let reported = Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
    let test_reported = reported.clone();
    let run = server.initialize(&Ctx::background(), move |address: &str, _e: &anyhow::Error| test_reported.lock().push(address.to_string())).await;
    assert!(run.is_ok());
    assert_eq!(*reported.lock(), vec![taken_addr]);
}

#[tokio::test]
async fn init_fails_when_no_address_can_be_bound() {
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut server = xhttp::new_server(vec![taken.local_addr().unwrap().to_string()]);
    server.use_fallback(echo_handler());
    let calls = Arc::new(AtomicUsize::new(0));
    let test_calls = calls.clone();
    let error = server.initialize(&Ctx::background(), move |_a: &str, _e: &anyhow::Error| { test_calls.fetch_add(1, Ordering::SeqCst); }).await.err().expect("init must fail");
    assert_eq!(error.to_string(), "no available interface found");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_client_that_never_finishes_the_header_is_cut_off_by_the_read_header_timeout() {
    let mut server = xhttp::new_server(vec!["127.0.0.1:0".into()]);
    server.use_fallback(echo_handler()).use_read_header_timeout(Duration::from_millis(300));
    let server = Arc::new(server);
    let run = server.initialize(&Ctx::background(), |_a: &str, _e: &anyhow::Error| {}).await.unwrap();
    tokio::spawn(async move {
        let _ = run().await;
    });
    let address = server.listener.lock().as_ref().unwrap().addrs()[0];
    let mut tcp_stream = tokio::net::TcpStream::connect(address).await.unwrap();
    tcp_stream.write_all(b"GET /echo HTTP/1.1\r\nHost: h\r\n").await.unwrap();
    let test_now = Instant::now();
    let mut out = Vec::new();
    let test_timeout = tokio::time::timeout(Duration::from_secs(5), tcp_stream.read_to_end(&mut out)).await;
    assert!(test_timeout.is_ok(), "the server kept a half-sent header open");
    assert!(test_now.elapsed() < Duration::from_secs(4));
}

#[tokio::test]
async fn a_request_header_far_beyond_the_limit_is_refused() {
    let (_srv, address) = serve(echo_handler()).await;
    let mut tcp_stream = tokio::net::TcpStream::connect(address).await.unwrap();
    // hyper checks the limit per read of its buffer, so a head slightly above the limit may still be parsed
    let big = "a".repeat(xhttp::DEFAULT_MAX_HEADER_BYTES * 4);
    let _ = tcp_stream.write_all(format!("GET /echo HTTP/1.1\r\nHost: h\r\nX-Big: {big}\r\n\r\n").as_bytes()).await;
    let mut out = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(5), tcp_stream.read_to_end(&mut out)).await;
    let text = String::from_utf8_lossy(&out);
    assert!(!text.starts_with("HTTP/1.1 200"), "an oversized header was served: {}", &text[..text.len().min(80)]);
}

#[tokio::test]
async fn connection_states_follow_new_active_idle_closed() {
    let states = Arc::new(parking_lot::Mutex::new(Vec::<xhttp::ConnState>::new()));
    let seen = states.clone();
    let mut server = xhttp::new_server(vec!["127.0.0.1:0".into()]);
    server.use_fallback(echo_handler());
    server.http_server.get_mut().conn_state = Some(Arc::new(move |_c: &dyn std::any::Any, state| seen.lock().push(state)));
    let server = Arc::new(server);
    let run = server.initialize(&Ctx::background(), |_a: &str, _e: &anyhow::Error| {}).await.unwrap();
    tokio::spawn(async move {
        let _ = run().await;
    });
    let address = server.listener.lock().as_ref().unwrap().addrs()[0];
    let _ = get_raw(address, "/echo").await;
    wait_until(|| states.lock().last() == Some(&xhttp::ConnState::StateClosed)).await;
    use xhttp::ConnState::*;
    let got = states.lock().clone();
    assert_eq!(got.first(), Some(&StateNew));
    assert!(got.contains(&StateActive), "{got:?}");
    assert_eq!(got.last(), Some(&StateClosed));
}

#[test]
fn the_use_methods_configure_the_embedded_server() {
    let mut server = xhttp::new_server(vec!["a:1".into(), "b:2".into()]);
    server.use_idle_timeout(Duration::from_secs(1))
        .use_read_timeout(Duration::from_secs(2))
        .use_read_header_timeout(Duration::from_secs(3))
        .use_write_timeout(Duration::from_secs(4));
    let http_server = server.http_server.lock();
    assert_eq!(http_server.idle_timeout, Duration::from_secs(1));
    assert_eq!(http_server.read_timeout, Duration::from_secs(2));
    assert_eq!(http_server.read_header_timeout, Duration::from_secs(3));
    assert_eq!(http_server.write_timeout, Duration::from_secs(4));
    assert_eq!(http_server.max_header_bytes, xhttp::DEFAULT_MAX_HEADER_BYTES);
    assert_eq!(server.addrs, vec!["a:1".to_string(), "b:2".to_string()]);
}

// ---- h2c: HTTP/2 with prior knowledge on a plain connection (gRPC) next to HTTP/1 on the same listener ----

async fn h2c_get(address: std::net::SocketAddr, path: &str, header: &str) -> (hyper::Version, u16, String) {
    use http_body_util::BodyExt;
    let io = hyper_util::rt::TokioIo::new(tokio::net::TcpStream::connect(address).await.unwrap());
    let (mut send, connection) = hyper::client::conn::http2::handshake::<_, _, http_body_util::Empty<bytes::Bytes>>(hyper_util::rt::TokioExecutor::new(), io).await.unwrap();
    tokio::spawn(connection);
    let req = hyper::Request::builder().uri(format!("http://h{path}")).header("X-In", header).body(http_body_util::Empty::new()).unwrap();
    let response = send.send_request(req).await.unwrap();
    let (version, status) = (response.version(), response.status().as_u16());
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (version, status, String::from_utf8_lossy(&body).into_owned())
}

#[tokio::test]
async fn http2_with_prior_knowledge_is_served_on_a_plain_connection() {
    let (_srv, address) = serve(echo_handler()).await;
    let (version, status, body) = h2c_get(address, "/echo", "h2").await;
    assert_eq!((version, status, body.as_str()), (hyper::Version::HTTP_2, 200, "GET /echo in=h2 remote_ok=true"));
    let (_, status, body) = h2c_get(address, "/nothing", "h2").await;
    assert_eq!((status, body.as_str()), (404, "no"));
}

#[tokio::test]
async fn http1_on_the_same_listener_is_served_as_before_h2c_was_enabled() {
    let (_srv, address) = serve(echo_handler()).await;
    // the HTTP/2 client first, then plain HTTP/1 requests, the one that starts like the preface ("P") and a request shorter than
    // the preface (HTTP/1.0 without headers, 22 bytes) included
    assert_eq!(h2c_get(address, "/echo", "x").await.1, 200);
    let response = get(address, "/echo").await;
    assert_eq!((response.status, response.text().as_str()), (200, "GET /echo in= remote_ok=true"));
    let mut tcp_stream = tokio::net::TcpStream::connect(address).await.unwrap();
    tcp_stream.write_all(b"POST /echo HTTP/1.1\r\nHost: h\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await.unwrap();
    assert_eq!(read_reply(&mut tcp_stream).await.text(), "POST /echo in= remote_ok=true");
    let mut tcp_stream = tokio::net::TcpStream::connect(address).await.unwrap();
    tcp_stream.write_all(b"GET /echo HTTP/1.0\r\n\r\n").await.unwrap();
    assert_eq!(read_reply(&mut tcp_stream).await.status, 200);
}

#[tokio::test]
async fn a_preface_that_arrives_in_pieces_is_still_h2c() {
    let (_srv, address) = serve(echo_handler()).await;
    let mut tcp_stream = tokio::net::TcpStream::connect(address).await.unwrap();
    for piece in [&b"PRI * HT"[..], b"TP/2.0\r\n\r\nSM", b"\r\n\r\n"] {
        tcp_stream.write_all(piece).await.unwrap();
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    // the server answers the preface with its SETTINGS frame (type 4, no flags, stream 0)
    let mut head = [0u8; 9];
    tokio::time::timeout(Duration::from_secs(5), tcp_stream.read_exact(&mut head)).await.expect("no SETTINGS from the server").unwrap();
    assert_eq!((head[3], head[5..9].to_vec()), (4, vec![0; 4]));
}
