//! A panicking request handler must not take the server down (DOS-79).
//!
//! Go recovers a handler panic per request: net/http logs it and drops the connection, s3.lite's criticalErrorHandler
//! (the outermost handler) logs it and answers 500 InternalError; the process keeps serving. These tests run the real
//! `internal::http::Server` (hyper, the production accept loop) over TCP with handlers that panic, several times in a
//! row, in every shape the port uses (async handler, sync handler, a panic inside a sync-over-async bridge, the
//! production `setCriticalErrorHandler` wrapper), and require that a normal request is still answered afterwards.
//! This is the legacy stack: shim handlers behind `UseHandler` (the bridge of `s3lite-services`) wrapped by the production
//! `setCriticalErrorHandler`. A plain tower fallback that panics is covered in s3lite-http (tests/it/panics.rs), the shim
//! handler shapes alone in s3lite-services (tests/legacy_http/panics.rs). The same for the grid (single and stream handlers
//! that panic) lives in s3lite-grid: tests/panic_isolation.rs.
use s3lite_api::internal::http as xhttp;
use s3lite_api::internal::http::ServerLegacyExt as _;
use s3lite_ctx::Ctx;
use s3lite_api::vendor::net_http as nh;
use s3lite_api::vendor::net_http::ResponseWriter;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn reply(w: &mut dyn ResponseWriter, code: i32, body: &str) {
    w.WriteHeader(code);
    let _ = w.Write(body.as_bytes());
}

// "/panic-async" and "/panic-block-on" panic after the handler was entered; "/panic-unwind-drop" panics with an unpolled
// inner call alive (see the arm); "/panic-late" panics after the reply
// header and part of the body were written; "/panic-sync" is a Go-style synchronous handler; the rest answers 200.
fn handler() -> nh::Handler {
    nh::HandlerFunc::new(|mut w: nh::ResponseWriterHandle, r: nh::Request| async move {
        match r.URL.Path.as_str() {
            "/panic-async" => panic!("boom: async handler"),
            "/panic-block-on" => {
                s3lite_rt::block_on(async { panic!("boom: inside the sync-over-async bridge") });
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
            "/panic-uninitialised" => {
                // an empty service slot (AppState) panics with the typed NotInitialized payload
                let slot: s3lite_api::cmd::Svc<String> = s3lite_api::cmd::Svc::new();
                reply(&mut w, 200, &slot.len().to_string());
            }
            "/panic-sync" => {
                let sync = nh::HandlerFunc::from_fn(|_w, _r| panic!("boom: sync handler"));
                sync.ServeHTTP(w, r).await;
            }
            _ => reply(&mut w, 200, "ok"),
        }
    })
}

async fn start(port: u16, h: nh::Handler) -> Arc<xhttp::Server> {
    let mut srv = xhttp::NewServer(vec![format!("127.0.0.1:{}", port)]);
    srv.UseHandler(h);
    let srv = Arc::new(srv);
    let serve = srv.Init(&Ctx::background(), |addr: &str, err: &anyhow::Error| panic!("listen {addr}: {err}")).await.unwrap();
    tokio::spawn(async move {
        let _ = serve().await;
    });
    srv
}

// One request on its own connection; the whole response up to EOF (the server closes: Connection: close).
async fn get(port: u16, path: &str) -> String {
    let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    s.write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
    let mut out = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(5), s.read_to_end(&mut out)).await;
    String::from_utf8_lossy(&out).to_string()
}

async fn assert_serves(port: u16) {
    let r = get(port, "/healthy").await;
    assert!(r.starts_with("HTTP/1.1 200") && r.contains("\r\n2\r\nok\r\n"), "server stopped answering after a panic: {r:?}");
}

async fn panics_keep_the_server_up(port: u16, h: nh::Handler) {
    let _srv = start(port, h).await;
    assert_serves(port).await;
    for round in 0..3 {
        for path in ["/panic-async", "/panic-block-on", "/panic-sync", "/panic-unwind-drop"] {
            let r = get(port, path).await;
            assert!(r.starts_with("HTTP/1.1 500"), "round {round} {path}: want 500, got {r:?}");
            assert_serves(port).await;
        }
        // The reply had started: the status line is out, the connection is cut, the server keeps serving.
        let r = get(port, "/panic-late").await;
        assert!(r.starts_with("HTTP/1.1 200") || r.is_empty(), "round {round} late panic: {r:?}");
        assert_serves(port).await;
    }
}

// The bare-handler variants (the server itself answers 500 and keeps serving) live in s3lite-http and s3lite-services (see above).

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn critical_error_handler_answers_500_and_survives() {
    // the production stack: setCriticalErrorHandler is the outermost handler (server_main)
    panics_keep_the_server_up(19711, s3lite_api::cmd::setCriticalErrorHandler(handler())).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn single_worker_runtime_survives_repeated_panics() {
    // one worker thread: a panic that left the worker unusable would hang every later request
    panics_keep_the_server_up(19712, s3lite_api::cmd::setCriticalErrorHandler(handler())).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_panics_do_not_stop_other_requests() {
    let port = 19713;
    let _srv = start(port, s3lite_api::cmd::setCriticalErrorHandler(handler())).await;
    let mut calls = Vec::new();
    for i in 0..24 {
        calls.push(tokio::spawn(async move {
            let path = if i % 2 == 0 { "/panic-async" } else { "/ok" };
            (path, get(port, path).await)
        }));
    }
    for c in calls {
        let (path, r) = c.await.unwrap();
        let want = if path == "/ok" { "HTTP/1.1 200" } else { "HTTP/1.1 500" };
        assert!(r.starts_with(want), "{path}: {r:?}");
    }
    assert_serves(port).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_uninstalled_service_is_answered_503_not_500() {
    // Svc deref of an empty slot raises NotInitialized; the recovery layer answers ServerNotInitialized (503)
    let port = 19714;
    let _srv = start(port, s3lite_api::cmd::setCriticalErrorHandler(handler())).await;
    for _ in 0..3 {
        let r = get(port, "/panic-uninitialised").await;
        assert!(r.starts_with("HTTP/1.1 503"), "want 503, got {r:?}");
        assert!(r.contains("XMinioServerNotInitialized"), "{r:?}");
        assert_serves(port).await;
    }
}
