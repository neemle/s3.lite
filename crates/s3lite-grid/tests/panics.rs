//! Panic paths of the transport (spec directive 5): a panicking handler or callback is contained, the error text of
//! the panic reaches the caller, and the connection (and the process) keeps serving.
//!
//! tests/panic_isolation.rs pins the happy shape (a handler that panics is answered and the grid keeps serving); this
//! file pins the message that travels to the caller, the payload kinds, and the callbacks of `ManagerOptions` that run
//! on connection tasks (byte counters, the token validator).
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid::*;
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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_panicking_and_healthy_calls_do_not_disturb_each_other() {
    let grid = setup_test_grid(2).await.unwrap();
    let (local, remote) = (grid.managers[0].clone(), grid.managers[1].clone());
    remote.register_single_handler(HANDLER_TEST, single_panicking(), &[]).unwrap();
    let conn = local.connection(&grid.hosts[1]).unwrap();
    conn.wait_for_connect(Ctx::background()).await.unwrap();

    let mut calls = Vec::new();
    for i in 0..40 {
        let c = conn.clone();
        calls.push(tokio::spawn(async move {
            let req: &[u8] = if i % 2 == 0 { b"literal" } else { b"fine" };
            (i, c.request(Ctx::background(), HANDLER_TEST, req).await)
        }));
    }
    for c in calls {
        let (i, res) = c.await.unwrap();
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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stream_handler_panic_ends_the_stream_with_its_message() {
    let grid = setup_test_grid(2).await.unwrap();
    let (local, remote) = (grid.managers[0].clone(), grid.managers[1].clone());
    let h: StreamHandlerFn = Arc::new(|_ctx: Ctx, payload: Vec<u8>, _in: Option<mpsc::Receiver<Vec<u8>>>, response: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> {
        Box::pin(async move {
            if payload == b"panic" {
                panic!("boom: stream message");
            }
            let _ = response.send(payload).await;
            None
        })
    });
    // the caller needs the registration too: it takes the channel capacities of the stream from its own manager
    for m in [&local, &remote] {
        m.register_streaming_handler(HANDLER_TEST, StreamHandler { handle: h.clone(), subroute: String::new(), out_capacity: 1, in_capacity: 1 }).unwrap();
    }
    let conn = local.connection(&grid.hosts[1]).unwrap();
    conn.wait_for_connect(Ctx::background()).await.unwrap();

    let mut stream = conn.new_stream(Ctx::background(), HANDLER_TEST, b"panic").await.unwrap();
    let mut res = stream.responses.recv().await.unwrap();
    let error = res.err.take().expect("the stream ends with the panic as its error");
    assert_eq!(error.to_string(), "handler panic: boom: stream message");

    let mut stream = conn.new_stream(Ctx::background(), HANDLER_TEST, b"alive").await.unwrap();
    assert_eq!(stream.responses.recv().await.unwrap().msg.unwrap(), b"alive");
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
        for m in &self.managers {
            m.debug_msg(DEBUG_SHUTDOWN, &[]);
        }
        for s in &self.servers {
            s.close();
        }
    }
}

/// Two managers over real TCP; `tweak` edits the options of each (called with the node index).
async fn pair(tweak: impl Fn(usize, &mut ManagerOptions)) -> Pair {
    let (hosts, listeners) = get_hosts(2).unwrap();
    let dialer = NetDialer { timeout: Duration::from_secs(1) };
    let (ready_tx, ready_rx) = tokio::sync::watch::channel(true);
    std::mem::forget(ready_tx);
    let mut managers = vec![];
    let mut servers = vec![];
    for (i, l) in listeners.into_iter().enumerate() {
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
        let m = new_manager(Ctx::background(), options).unwrap();
        let r = MuxRouter::new();
        r.handle(ROUTE_PATH, m.handler(Arc::new(dummy_request_validate)));
        servers.push(start_http_server(l, &r));
        managers.push(m);
    }
    Pair { managers, servers, hosts }
}

async fn wait_connected(p: &Pair, secs: u64) {
    let ctx = Ctx::background().with_timeout(Duration::from_secs(secs));
    for (i, m) in p.managers.iter().enumerate() {
        let other = &p.hosts[1 - i];
        m.connection(other).unwrap().wait_for_connect(ctx.clone()).await.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_panicking_byte_counter_costs_one_connection_not_the_node() {
    let armed = Arc::new(AtomicBool::new(false));
    let fired = Arc::new(AtomicUsize::new(0));
    let p = pair(|_, o| {
        let (armed, fired) = (armed.clone(), fired.clone());
        o.incoming = Some(Arc::new(move |_n: i64| {
            if armed.swap(false, Ordering::SeqCst) {
                fired.fetch_add(1, Ordering::SeqCst);
                panic!("boom: byte counter");
            }
        }));
    })
    .await;
    for m in &p.managers {
        m.register_single_handler(HANDLER_TEST, Arc::new(|b: Vec<u8>| (Some(b), None)), &[]).unwrap();
    }
    wait_connected(&p, 10).await;
    let conn = p.managers[0].connection(&p.hosts[1]).unwrap();
    assert_eq!(conn.request(Ctx::background(), HANDLER_TEST, b"before").await.unwrap(), b"before");

    // the next frame read on either side trips the counter once
    armed.store(true, Ordering::SeqCst);
    let _ = conn.request(Ctx::background(), HANDLER_TEST, b"trip").await;
    assert_eq!(fired.load(Ordering::SeqCst), 1, "the counter ran and panicked exactly once");

    // the panic was caught in the read loop: the pair finds its way back and serves again
    let ctx = Ctx::background().with_timeout(Duration::from_secs(20));
    conn.wait_for_connect(ctx).await.unwrap();
    let mut answered = false;
    for _ in 0..200 {
        if let Ok(b) = conn.request(Ctx::background().with_timeout(Duration::from_secs(2)), HANDLER_TEST, b"after").await {
            assert_eq!(b, b"after");
            answered = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(answered, "the connection never recovered from the panicking counter");
    p.close();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_panicking_token_validator_is_answered_not_fatal_and_the_next_connect_succeeds() {
    let armed = Arc::new(AtomicBool::new(true));
    let tripped = Arc::new(AtomicUsize::new(0));
    let p = pair(|_, o| {
        let (armed, tripped) = (armed.clone(), tripped.clone());
        o.auth_token = Some(Arc::new(move |token: &str| {
            if armed.swap(false, Ordering::SeqCst) {
                tripped.fetch_add(1, Ordering::SeqCst);
                panic!("boom: token validator");
            }
            dummy_token_validate(token)
        }));
    })
    .await;
    // the first connect attempt hits the panic inside the guarded upgrade handler; the dialer retries by itself
    wait_connected(&p, 30).await;
    assert_eq!(tripped.load(Ordering::SeqCst), 1);
    for m in &p.managers {
        m.register_single_handler(HANDLER_TEST, Arc::new(|b: Vec<u8>| (Some(b), None)), &[]).unwrap();
    }
    let conn = p.managers[0].connection(&p.hosts[1]).unwrap();
    assert_eq!(conn.request(Ctx::background(), HANDLER_TEST, b"ok").await.unwrap(), b"ok");
    p.close();
}
