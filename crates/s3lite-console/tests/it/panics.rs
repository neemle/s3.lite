//! Panic paths: a panicking port implementation must cost one request, not the connection task or the server.
use crate::doubles::*;
use crate::harness::Console;
use s3lite_testkit::catch_panic;

#[tokio::test]
async fn a_panicking_backend_answers_500_and_the_server_keeps_serving() {
    let backend = MemBackend::new();
    let c = Console::start(backend.clone()).await;
    let token = c.login(ROOT_ACCESS, ROOT_SECRET).await.expect("login");
    *backend.panic_on_list.lock() = true;

    let boom = c.call("GET", "/api/v1/buckets", Some(&token), None).await;
    assert_eq!(boom.status, 500);
    assert_eq!(boom.json()["message"], "internal error");

    // the panic poisoned nothing: sessions, the backend and new connections still work
    *backend.panic_on_list.lock() = false;
    let ok = c.call("GET", "/api/v1/buckets", Some(&token), None).await;
    assert_eq!(ok.status, 200);
    assert!(ok.json()["total"].is_null(), "an empty list has no total (omitempty)");
    assert!(c.call("GET", "/api/v1/session", Some(&token), None).await.status == 200);
}

#[tokio::test]
async fn concurrent_requests_survive_a_panicking_one() {
    let backend = MemBackend::new();
    let c = Console::start(backend.clone()).await;
    let token = c.login(ROOT_ACCESS, ROOT_SECRET).await.expect("login");
    *backend.panic_on_list.lock() = true;
    let (a, b, d) = tokio::join!(
        c.call("GET", "/api/v1/buckets", Some(&token), None),
        c.call("GET", "/api/v1/session", Some(&token), None),
        c.call("GET", "/api/v1/login", None, None),
    );
    assert_eq!((a.status, b.status, d.status), (500, 200, 200));
}

#[test]
fn the_test_double_really_panics() {
    // guards the premise of the tests above: `catch_panic` sees the double's panic
    let backend = MemBackend::new();
    *backend.panic_on_list.lock() = true;
    let rt = tokio::runtime::Builder::new_current_thread().build().unwrap();
    let got = catch_panic(|| {
        use s3lite_console::console::ConsoleBackend;
        rt.block_on(backend.list_buckets())
    });
    assert_eq!(got.err().as_deref(), Some("backend exploded"));
}
