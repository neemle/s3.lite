//! A panicking fallback service must not take the server down.
//!
//! The reference recovers a handler panic per request (net/http logs it and drops the connection); here the server
//! answers 500 and the process keeps serving. The tests run the real `http::Server` over TCP with services that panic,
//! several times in a row, in every shape (async handler, a service that panics in `call`, a panic inside a
//! sync-over-async bridge, a panic after the reply started), and require that a normal request is still answered
//! afterwards. Further families: panics inside callbacks the crate invokes (log hooks, certificate loaders, health
//! checks, lookups).
use crate::common::{app, get, get_raw, reply, serve, Reply};
use axum::body::Body;
use std::net::SocketAddr;
use std::task::{Context, Poll};
use tower::Service;

// "/panic-async" and "/panic-block-on" panic after the handler was entered; "/panic-late" panics after the reply header
// and part of the body were written; "/panic-sync" is answered by a service that panics in `call`; the rest answers 200.
fn router() -> axum::Router {
    app(|request| async move {
        match request.uri().path() {
            "/panic-async" => panic!("boom: async handler"),
            "/panic-block-on" => {
                s3lite_rt::block_on(async { panic!("boom: inside the sync-over-async bridge") });
                unreachable!()
            }
            "/panic-late" => late_panic(),
            _ => reply(200, "ok"),
        }
    })
}

// A reply whose body starts with a chunk and then panics while it is produced.
fn late_panic() -> axum::response::Response {
    let stream = futures::stream::unfold(0, |n| async move {
        match n {
            0 => Some((Ok::<_, std::io::Error>(bytes::Bytes::from_static(b"partial body")), 1)),
            _ => panic!("boom: after the reply started"),
        }
    });
    axum::response::Response::builder().status(200).body(Body::from_stream(stream)).unwrap()
}

/// A service that panics in `call` itself, before it has a future to return.
#[derive(Clone)]
struct PanicsInCall(axum::Router);

impl Service<hyper::Request<Body>> for PanicsInCall {
    type Response = hyper::Response<Body>;
    type Error = std::convert::Infallible;
    type Future = <axum::Router as Service<hyper::Request<Body>>>::Future;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Service::<hyper::Request<Body>>::poll_ready(&mut self.0, cx)
    }

    fn call(&mut self, req: hyper::Request<Body>) -> Self::Future {
        if req.uri().path() == "/panic-sync" {
            panic!("boom: service call");
        }
        Service::<hyper::Request<Body>>::call(&mut self.0, req)
    }
}

async fn start(service: PanicsInCall) -> (std::sync::Arc<s3lite_http::internal::http::Server>, SocketAddr) {
    let mut srv = s3lite_http::internal::http::new_server(vec!["127.0.0.1:0".to_string()]);
    srv.use_fallback(service);
    let srv = std::sync::Arc::new(srv);
    let run = srv.initialize(&s3lite_ctx::Ctx::background(), |listen_address: &str, error: &anyhow::Error| panic!("listen {listen_address}: {error}")).await.unwrap();
    tokio::spawn(async move {
        let _ = run().await;
    });
    let address = srv.listener.lock().as_ref().unwrap().addrs()[0];
    (srv, address)
}

async fn assert_serves(address: SocketAddr) {
    let response = get(address, "/healthy").await;
    assert!(response.status == 200 && response.text() == "ok", "server stopped answering after a panic: {response:?}");
}

async fn assert_panic_round(address: SocketAddr, round: i32) {
    for path in ["/panic-async", "/panic-block-on", "/panic-sync"] {
        let response = get(address, path).await;
        assert_eq!(response.status, 500, "round {round} {path}: {response:?}");
        assert_serves(address).await;
    }
    // The reply had started: the status line is out, the connection is cut, the server keeps serving.
    let raw = get_raw(address, "/panic-late").await;
    assert!(raw.starts_with(b"HTTP/1.1 200") || raw.is_empty(), "round {round} late panic: {:?}", String::from_utf8_lossy(&raw));
    assert_serves(address).await;
}

async fn panics_keep_the_server_up() {
    let (_srv, address) = start(PanicsInCall(router())).await;
    assert_serves(address).await;
    for round in 0..3 {
        assert_panic_round(address, round).await;
    }
}

/// Request number `index`: even ones hit a panicking handler, odd ones the plain one.
async fn alternating_call(address: SocketAddr, index: i32) -> (&'static str, Reply) {
    let path = if index % 2 == 0 { "/panic-async" } else { "/ok" };
    (path, get(address, path).await)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn http_server_survives_handler_panics() {
    panics_keep_the_server_up().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn single_worker_runtime_survives_repeated_panics() {
    // one worker thread: a panic that left the worker unusable would hang every later request
    panics_keep_the_server_up().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_panics_do_not_stop_other_requests() {
    let (_srv, address) = serve(router()).await;
    let calls: Vec<_> = (0..24).map(|index| tokio::spawn(alternating_call(address, index))).collect();
    for call in calls {
        let (path, response) = call.await.unwrap();
        let want = if path == "/ok" { 200 } else { 500 };
        assert_eq!(response.status, want, "{path}: {response:?}");
    }
    assert_serves(address).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_in_flight_counter_is_released_when_a_handler_panics() {
    let (server, address) = serve(router()).await;
    for _ in 0..5 {
        assert_eq!(get(address, "/panic-async").await.status, 500);
    }
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while server.get_request_count() != 0 {
        assert!(std::time::Instant::now() < until, "request counter leaked: {}", server.get_request_count());
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_panic_is_reported_to_the_error_log_with_the_request() {
    let lines = std::sync::Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
    let sink = lines.clone();
    let mut server = s3lite_http::internal::http::new_server(vec!["127.0.0.1:0".to_string()]);
    server.use_fallback(router()).use_custom_logger(std::sync::Arc::new(move |line: &str| sink.lock().push(line.to_string())));
    let server = std::sync::Arc::new(server);
    let run = server.initialize(&s3lite_ctx::Ctx::background(), |listen_address: &str, error: &anyhow::Error| panic!("listen {listen_address}: {error}")).await.unwrap();
    tokio::spawn(async move {
        let _ = run().await;
    });
    let address = server.listener.lock().as_ref().unwrap().addrs()[0];
    assert_eq!(get(address, "/panic-async").await.status, 500);
    let got = lines.lock().clone();
    assert!(got.iter().any(|line| line.contains("panic serving") && line.contains("GET /panic-async") && line.contains("boom: async handler")), "{got:?}");
}
