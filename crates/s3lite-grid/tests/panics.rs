//! Panic paths of the transport (spec directive 5): a panicking handler or callback is contained, the error text of
//! the panic reaches the caller, and the connection (and the process) keeps serving.
//!
//! tests/panic_isolation.rs pins the happy shape (a handler that panics is answered and the grid keeps serving); this
//! file pins the message that travels to the caller, the payload kinds, and the callbacks of `ManagerOptions` that run
//! on connection tasks (byte counters, the token validator).
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use anyhow::anyhow;
use s3lite_grid::internal::grid::{
    Connection, DEBUG_SHUTDOWN, HttpTestServer, Manager, ManagerOptions, MuxRouter, NetDialer,
    ROUTE_PATH, connect_ws, dummy_new_token, dummy_request_validate, dummy_token_validate,
    get_hosts, grid, manager, new_manager, panic_text, setup_test_grid, start_http_server, stream,
};
use s3lite_grid::internal::grid::handlers::{
    HANDLER_TEST, RemoteErr, Requester, SingleHandlerFn, StreamHandler, StreamHandlerFn, Streamer,
};
use base64::Engine as _;
use s3lite_testkit::catch_panic;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

// ---------------------------------------------------------------------------
// panicText
// ---------------------------------------------------------------------------

#[test]
fn panic_text_reads_str_string_and_names_other_payloads() {
    let literal = catch_panic(|| -> u8 { panic!("a literal") });
    assert_eq!(literal, Err("a literal".to_string()));
    let payload = std::panic::catch_unwind(|| -> u8 { panic!("a literal") }).unwrap_err();
    assert_eq!(panic_text(payload.as_ref()), "a literal");
    let n = 7;
    let payload = std::panic::catch_unwind(|| -> u8 { panic!("formatted {n}") }).unwrap_err();
    assert_eq!(panic_text(payload.as_ref()), "formatted 7");
    let payload = std::panic::catch_unwind(|| -> u8 { std::panic::panic_any(42_u32) }).unwrap_err();
    assert_eq!(panic_text(payload.as_ref()), "non-string panic payload");
}

// ---------------------------------------------------------------------------
// handler panics: the text of the panic reaches the caller
// ---------------------------------------------------------------------------

fn single_panicking() -> SingleHandlerFn {
    Arc::new(|payload: Vec<u8>| match payload.as_slice() {
        b"literal" => panic!("boom: literal message"),
        b"formatted" => {
            let n = 7;
            panic!("boom: formatted {n}")
        }
        b"other" => std::panic::panic_any(42_u32),
        _ => (Some(payload), None),
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_single_handler_panic_reaches_the_caller_with_its_message() {
    let grid = setup_test_grid(2).await.unwrap();
    let (local, remote) = (grid.managers[0].clone(), grid.managers[1].clone());
    remote.register_single_handler(HANDLER_TEST, single_panicking(), &[]).unwrap();
    let conn = local.connection(&grid.hosts[1]).unwrap();
    conn.wait_for_connect(Ctx::background()).await.unwrap();

    for (req, want) in [
        (&b"literal"[..], "handleMessages: panic recovered: boom: literal message"),
        (&b"formatted"[..], "handleMessages: panic recovered: boom: formatted 7"),
        (&b"other"[..], "handleMessages: panic recovered: non-string panic payload"),
    ] {
        let error = conn.request(Ctx::background(), HANDLER_TEST, req).await.unwrap_err();
        assert_eq!(error.to_string(), want);
        assert!(s3lite_errkit::find::<_, RemoteErr>(&error).is_some(), "the panic travels as a RemoteErr: {error:?}");
        // the same connection answers the next call
        assert_eq!(conn.request(Ctx::background(), HANDLER_TEST, b"fine").await.unwrap(), b"fine");
    }
    grid.cleanup();
}

async fn call_alternating(conn: Arc<Connection>, i: i32) -> (i32, anyhow::Result<Vec<u8>>) {
    let req: &[u8] = if i % 2 == 0 { b"literal" } else { b"fine" };
    (i, conn.request(Ctx::background(), HANDLER_TEST, req).await)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_panicking_and_healthy_calls_do_not_disturb_each_other() {
    let grid = setup_test_grid(2).await.unwrap();
    let (local, remote) = (grid.managers[0].clone(), grid.managers[1].clone());
    remote.register_single_handler(HANDLER_TEST, single_panicking(), &[]).unwrap();
    let conn = local.connection(&grid.hosts[1]).unwrap();
    conn.wait_for_connect(Ctx::background()).await.unwrap();

    let mut calls = Vec::new();
    for i in 0..40 {
        calls.push(tokio::spawn(call_alternating(conn.clone(), i)));
    }
    for value in calls {
        let (i, res) = value.await.unwrap();
        if i % 2 == 0 {
            assert!(res.unwrap_err().to_string().contains("boom: literal message"), "call {i}");
        } else {
            assert_eq!(res.unwrap(), b"fine", "call {i}");
        }
    }
    // no mux was leaked by the panicking calls
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(conn.outgoing.size(), 0);
    grid.cleanup();
}

async fn echo_or_panic(payload: Vec<u8>, response: mpsc::Sender<Vec<u8>>) -> Option<RemoteErr> {
    if payload == b"panic" {
        panic!("boom: stream message");
    }
    let _ = response.send(payload).await;
    None
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stream_handler_panic_ends_the_stream_with_its_message() {
    let grid = setup_test_grid(2).await.unwrap();
    let (local, remote) = (grid.managers[0].clone(), grid.managers[1].clone());
    let stream_handler_fn: StreamHandlerFn = Arc::new(|_ctx: Ctx, payload: Vec<u8>, response: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> {
        Box::pin(echo_or_panic(payload, response))
    });
    // the caller needs the registration too: it takes the channel capacities of the stream from its own manager
    for item in [&local, &remote] {
        item.register_streaming_handler(HANDLER_TEST, StreamHandler { handle: stream_handler_fn.clone(), subroute: String::new(), out_capacity: 1 }).unwrap();
    }
    let conn = local.connection(&grid.hosts[1]).unwrap();
    conn.wait_for_connect(Ctx::background()).await.unwrap();

    let mut stream = conn.new_stream(Ctx::background(), HANDLER_TEST, b"panic").await.unwrap();
    let error = stream.results(|_| Ok(())).await.expect_err("the stream ends with the panic as its error");
    assert_eq!(error.to_string(), "handler panic: boom: stream message");

    let mut stream = conn.new_stream(Ctx::background(), HANDLER_TEST, b"alive").await.unwrap();
    let mut got = vec![];
    stream.results(|bytes| { got.push(bytes); Ok(()) }).await.unwrap();
    assert_eq!(got, vec![b"alive".to_vec()]);
    grid.cleanup();
}

// ---------------------------------------------------------------------------
// callbacks of ManagerOptions that run on connection tasks
// ---------------------------------------------------------------------------

struct Pair {
    managers: Vec<Arc<Manager>>,
    servers: Vec<HttpTestServer>,
    hosts: Vec<String>,
}

impl Pair {
    fn close(&self) {
        for manager in &self.managers {
            manager.debug_msg(DEBUG_SHUTDOWN, &[]);
        }
        for server in &self.servers {
            server.close();
        }
    }
}

/// Two managers over real TCP; `tweak` edits the options of each (called with the node index).
async fn pair(tweak: impl Fn(usize, &mut ManagerOptions)) -> Pair {
    let (hosts, listeners) = get_hosts(2);
    let dialer = NetDialer;
    let (ready_tx, ready_rx) = tokio::sync::watch::channel(true);
    std::mem::forget(ready_tx);
    let mut managers = vec![];
    let mut servers = vec![];
    for (i, value) in listeners.into_iter().enumerate() {
        let mut options = ManagerOptions {
            dialer: Some(connect_ws(Some(dialer.dial_context()), Arc::new(dummy_new_token), None)),
            local: hosts[i].clone(),
            hosts: hosts.clone(),
            auth_fn: Some(Arc::new(dummy_new_token)),
            auth_token: Some(Arc::new(dummy_token_validate)),
            block_connect: Some(ready_rx.clone()),
            route_path: ROUTE_PATH.to_string(),
            ..Default::default()
        };
        tweak(i, &mut options);
        let manager = new_manager(Ctx::background(), options).unwrap();
        let mux_router = MuxRouter::new();
        mux_router.handle(ROUTE_PATH, manager.handler(Arc::new(dummy_request_validate)));
        servers.push(start_http_server(value, &mux_router));
        managers.push(manager);
    }
    Pair { managers, servers, hosts }
}

async fn wait_connected(pair: &Pair, secs: u64) {
    let ctx = Ctx::background().with_timeout(Duration::from_secs(secs));
    for (i, message) in pair.managers.iter().enumerate() {
        let other = &pair.hosts[1 - i];
        message.connection(other).unwrap().wait_for_connect(ctx.clone()).await.unwrap();
    }
}

/// Panics with `message` the first time `armed` is set (and clears it), counting the trip in `counter`.
fn trip_once(armed: &AtomicBool, counter: &AtomicUsize, message: &str) {
    if armed.swap(false, Ordering::SeqCst) {
        counter.fetch_add(1, Ordering::SeqCst);
        panic!("{message}");
    }
}

fn panicking_byte_counter(armed: Arc<AtomicBool>, fired: Arc<AtomicUsize>) -> Arc<dyn Fn(i64) + Send + Sync> {
    Arc::new(move |_n: i64| trip_once(&armed, &fired, "boom: byte counter"))
}

fn panicking_token_validator(armed: Arc<AtomicBool>, tripped: Arc<AtomicUsize>) -> Arc<dyn Fn(&str) -> anyhow::Result<()> + Send + Sync> {
    Arc::new(move |token: &str| {
        trip_once(&armed, &tripped, "boom: token validator");
        dummy_token_validate(token)
    })
}

async fn answers_after_recovery(conn: &Arc<Connection>) -> bool {
    let timed = Ctx::background().with_timeout(Duration::from_secs(2));
    if let Ok(second) = conn.request(timed, HANDLER_TEST, b"after").await {
        assert_eq!(second, b"after");
        return true;
    }
    false
}

async fn wait_until_answered(conn: &Arc<Connection>) -> bool {
    for _ in 0..200 {
        if answers_after_recovery(conn).await {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    false
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_panicking_byte_counter_costs_one_connection_not_the_node() {
    let armed = Arc::new(AtomicBool::new(false));
    let fired = Arc::new(AtomicUsize::new(0));
    let test_pair = pair(|_, item| {
        item.incoming = Some(panicking_byte_counter(armed.clone(), fired.clone()));
    })
    .await;
    for manager in &test_pair.managers {
        manager.register_single_handler(HANDLER_TEST, Arc::new(|second: Vec<u8>| (Some(second), None)), &[]).unwrap();
    }
    wait_connected(&test_pair, 10).await;
    let conn = test_pair.managers[0].connection(&test_pair.hosts[1]).unwrap();
    assert_eq!(conn.request(Ctx::background(), HANDLER_TEST, b"before").await.unwrap(), b"before");

    // the next frame read on either side trips the counter once
    armed.store(true, Ordering::SeqCst);
    let _ = conn.request(Ctx::background(), HANDLER_TEST, b"trip").await;
    assert_eq!(fired.load(Ordering::SeqCst), 1, "the counter ran and panicked exactly once");

    // the panic was caught in the read loop: the pair finds its way back and serves again
    let ctx = Ctx::background().with_timeout(Duration::from_secs(20));
    conn.wait_for_connect(ctx).await.unwrap();
    assert!(wait_until_answered(&conn).await, "the connection never recovered from the panicking counter");
    test_pair.close();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_panicking_token_validator_is_answered_not_fatal_and_the_next_connect_succeeds() {
    let armed = Arc::new(AtomicBool::new(true));
    let tripped = Arc::new(AtomicUsize::new(0));
    let test_pair = pair(|_, item| {
        item.auth_token = Some(panicking_token_validator(armed.clone(), tripped.clone()));
    })
    .await;
    // the first connect attempt hits the panic inside the guarded upgrade handler; the dialer retries by itself
    wait_connected(&test_pair, 30).await;
    assert_eq!(tripped.load(Ordering::SeqCst), 1);
    for manager in &test_pair.managers {
        manager.register_single_handler(HANDLER_TEST, Arc::new(|bytes: Vec<u8>| (Some(bytes), None)), &[]).unwrap();
    }
    let conn = test_pair.managers[0].connection(&test_pair.hosts[1]).unwrap();
    assert_eq!(conn.request(Ctx::background(), HANDLER_TEST, b"ok").await.unwrap(), b"ok");
    test_pair.close();
}
