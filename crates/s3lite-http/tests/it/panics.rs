//! A panicking request handler must not take the server down.
//!
//! Go recovers a handler panic per request (net/http logs it and drops the connection); here the server answers 500 and
//! the process keeps serving. The tests run the real `http::Server` over TCP with handlers that panic, several times
//! in a row, in every shape the port uses (async handler, sync handler, a panic inside a sync-over-async bridge, a
//! panic with a pending inner call alive, a panic after the reply started), and require that a normal request is
//! still answered afterwards. Further families: panics inside callbacks the crate invokes (log hooks, certificate
//! loaders, health checks, lookups).
use crate::common::{get, get_raw, reply, serve};
use s3lite_gostd::vendor::net_http as nh;
use std::net::SocketAddr;

// "/panic-async" and "/panic-block-on" panic after the handler was entered; "/panic-unwind-drop" panics with an
// unpolled inner call alive; "/panic-late" panics after the reply header and part of the body were written;
// "/panic-sync" is a Go-style synchronous handler; the rest answers 200.
fn handler() -> nh::Handler {
    nh::HandlerFunc::new(|mut w: nh::ResponseWriterHandle, r: nh::Request| async move {
        match r.URL.Path.as_str() {
            "/panic-async" => panic!("boom: async handler"),
            "/panic-block-on" => {
                s3lite_gostd::vendor::util::block_on(async { panic!("boom: inside the sync-over-async bridge") });
            }
            "/panic-late" => {
                reply(&mut w, 200, "partial body");
                panic!("boom: after the reply started");
            }
            "/panic-unwind-drop" => {
                // a handler call that was never polled runs synchronously when it is dropped: during this unwind that
                // would be a second panic inside a destructor, which aborts the whole process
                let inner = nh::HandlerFunc::from_fn(|_w, _r| panic!("boom: inner handler run from a destructor"));
                let _pending = inner.ServeHTTP(w.clone(), r.clone());
                panic!("boom: outer handler with a pending inner call");
            }
            "/panic-sync" => {
                let sync = nh::HandlerFunc::from_fn(|_w, _r| panic!("boom: sync handler"));
                sync.ServeHTTP(w, r).await;
            }
            _ => reply(&mut w, 200, "ok"),
        }
    })
}

async fn assert_serves(addr: SocketAddr) {
    let r = get(addr, "/healthy").await;
    assert!(r.status == 200 && r.text() == "ok", "server stopped answering after a panic: {r:?}");
}

async fn panics_keep_the_server_up(h: nh::Handler) {
    let (_srv, addr) = serve(h).await;
    assert_serves(addr).await;
    for round in 0..3 {
        for path in ["/panic-async", "/panic-block-on", "/panic-sync", "/panic-unwind-drop"] {
            let r = get(addr, path).await;
            assert_eq!(r.status, 500, "round {round} {path}: {r:?}");
            assert_serves(addr).await;
        }
        // The reply had started: the status line is out, the connection is cut, the server keeps serving.
        let raw = get_raw(addr, "/panic-late").await;
        assert!(raw.starts_with(b"HTTP/1.1 200") || raw.is_empty(), "round {round} late panic: {:?}", String::from_utf8_lossy(&raw));
        assert_serves(addr).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn http_server_survives_handler_panics() {
    panics_keep_the_server_up(handler()).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn single_worker_runtime_survives_repeated_panics() {
    // one worker thread: a panic that left the worker unusable would hang every later request
    panics_keep_the_server_up(handler()).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_panics_do_not_stop_other_requests() {
    let (_srv, addr) = serve(handler()).await;
    let calls: Vec<_> = (0..24)
        .map(|i| {
            tokio::spawn(async move {
                let path = if i % 2 == 0 { "/panic-async" } else { "/ok" };
                (path, get(addr, path).await)
            })
        })
        .collect();
    for c in calls {
        let (path, r) = c.await.unwrap();
        let want = if path == "/ok" { 200 } else { 500 };
        assert_eq!(r.status, want, "{path}: {r:?}");
    }
    assert_serves(addr).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_in_flight_counter_is_released_when_a_handler_panics() {
    let (srv, addr) = serve(handler()).await;
    for _ in 0..5 {
        assert_eq!(get(addr, "/panic-async").await.status, 500);
    }
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while srv.GetRequestCount() != 0 {
        assert!(std::time::Instant::now() < until, "request counter leaked: {}", srv.GetRequestCount());
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}
