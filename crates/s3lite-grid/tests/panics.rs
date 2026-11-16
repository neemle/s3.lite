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
    assert_eq!(panicText(payload.as_ref()), "a literal");
    let n = 7;
    let payload = std::panic::catch_unwind(|| -> u8 { panic!("formatted {n}") }).unwrap_err();
    assert_eq!(panicText(payload.as_ref()), "formatted 7");
    let payload = std::panic::catch_unwind(|| -> u8 { std::panic::panic_any(42_u32) }).unwrap_err();
    assert_eq!(panicText(payload.as_ref()), "non-string panic payload");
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
    let grid = SetupTestGrid(2).await.unwrap();
    let (local, remote) = (grid.Managers[0].clone(), grid.Managers[1].clone());
    remote.RegisterSingleHandler(handlerTest, single_panicking(), &[]).unwrap();
    let conn = local.Connection(&grid.Hosts[1]).unwrap();
    conn.WaitForConnect(Ctx::background()).await.unwrap();

    for (req, want) in [
        (&b"literal"[..], "handleMessages: panic recovered: boom: literal message"),
        (&b"formatted"[..], "handleMessages: panic recovered: boom: formatted 7"),
        (&b"other"[..], "handleMessages: panic recovered: non-string panic payload"),
    ] {
        let err = conn.Request(Ctx::background(), handlerTest, req).await.unwrap_err();
        assert_eq!(err.to_string(), want);
        assert!(s3lite_errkit::find::<_, RemoteErr>(&err).is_some(), "the panic travels as a RemoteErr: {:?}", err);
        // the same connection answers the next call
        assert_eq!(conn.Request(Ctx::background(), handlerTest, b"fine").await.unwrap(), b"fine");
    }
    grid.Cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_panicking_and_healthy_calls_do_not_disturb_each_other() {
    let grid = SetupTestGrid(2).await.unwrap();
    let (local, remote) = (grid.Managers[0].clone(), grid.Managers[1].clone());
    remote.RegisterSingleHandler(handlerTest, single_panicking(), &[]).unwrap();
    let conn = local.Connection(&grid.Hosts[1]).unwrap();
    conn.WaitForConnect(Ctx::background()).await.unwrap();

    let mut calls = Vec::new();
    for i in 0..40 {
        let c = conn.clone();
        calls.push(tokio::spawn(async move {
            let req: &[u8] = if i % 2 == 0 { b"literal" } else { b"fine" };
            (i, c.Request(Ctx::background(), handlerTest, req).await)
        }));
    }
    for c in calls {
        let (i, res) = c.await.unwrap();
        if i % 2 == 0 {
            assert!(res.unwrap_err().to_string().contains("boom: literal message"), "call {}", i);
        } else {
            assert_eq!(res.unwrap(), b"fine", "call {}", i);
        }
    }
    // no mux was leaked by the panicking calls
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(conn.outgoing.Size(), 0);
    grid.Cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stream_handler_panic_ends_the_stream_with_its_message() {
    let grid = SetupTestGrid(2).await.unwrap();
    let (local, remote) = (grid.Managers[0].clone(), grid.Managers[1].clone());
    let h: StreamHandlerFn = Arc::new(|_ctx: Ctx, payload: Vec<u8>, _in: Option<mpsc::Receiver<Vec<u8>>>, resp: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> {
        Box::pin(async move {
            if payload == b"panic" {
                panic!("boom: stream message");
            }
            let _ = resp.send(payload).await;
            None
        })
    });
    // the caller needs the registration too: it takes the channel capacities of the stream from its own manager
    for m in [&local, &remote] {
        m.RegisterStreamingHandler(handlerTest, StreamHandler { Handle: h.clone(), Subroute: String::new(), OutCapacity: 1, InCapacity: 1 }).unwrap();
    }
    let conn = local.Connection(&grid.Hosts[1]).unwrap();
    conn.WaitForConnect(Ctx::background()).await.unwrap();

    let mut stream = conn.NewStream(Ctx::background(), handlerTest, b"panic").await.unwrap();
    let mut res = stream.responses.recv().await.unwrap();
    let err = res.Err.take().expect("the stream ends with the panic as its error");
    assert_eq!(err.to_string(), "handler panic: boom: stream message");

    let mut stream = conn.NewStream(Ctx::background(), handlerTest, b"alive").await.unwrap();
    assert_eq!(stream.responses.recv().await.unwrap().Msg.unwrap(), b"alive");
    grid.Cleanup();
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
            m.debugMsg(debugShutdown, &[]);
        }
        for s in &self.servers {
            s.Close();
        }
    }
}

/// Two managers over real TCP; `tweak` edits the options of each (called with the node index).
async fn pair(tweak: impl Fn(usize, &mut ManagerOptions)) -> Pair {
    let (hosts, listeners) = getHosts(2).unwrap();
    let dialer = NetDialer { Timeout: Duration::from_secs(1) };
    let (ready_tx, ready_rx) = tokio::sync::watch::channel(true);
    std::mem::forget(ready_tx);
    let mut managers = vec![];
    let mut servers = vec![];
    for (i, l) in listeners.into_iter().enumerate() {
        let mut opts = ManagerOptions {
            Dialer: Some(ConnectWS(Some(dialer.DialContext()), Arc::new(dummyNewToken), None)),
            Local: hosts[i].clone(),
            Hosts: hosts.clone(),
            AuthFn: Some(Arc::new(dummyNewToken)),
            AuthToken: Some(Arc::new(dummyTokenValidate)),
            BlockConnect: Some(ready_rx.clone()),
            RoutePath: RoutePath.to_string(),
            ..Default::default()
        };
        tweak(i, &mut opts);
        let m = NewManager(Ctx::background(), opts).unwrap();
        let r = MuxRouter::new();
        r.Handle(RoutePath, m.Handler(Arc::new(dummyRequestValidate)));
        servers.push(startHTTPServer(l, &r));
        managers.push(m);
    }
    Pair { managers, servers, hosts }
}

async fn wait_connected(p: &Pair, secs: u64) {
    let ctx = Ctx::background().with_timeout(Duration::from_secs(secs));
    for (i, m) in p.managers.iter().enumerate() {
        let other = &p.hosts[1 - i];
        m.Connection(other).unwrap().WaitForConnect(ctx.clone()).await.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_panicking_byte_counter_costs_one_connection_not_the_node() {
    let armed = Arc::new(AtomicBool::new(false));
    let fired = Arc::new(AtomicUsize::new(0));
    let p = pair(|_, o| {
        let (armed, fired) = (armed.clone(), fired.clone());
        o.Incoming = Some(Arc::new(move |_n: i64| {
            if armed.swap(false, Ordering::SeqCst) {
                fired.fetch_add(1, Ordering::SeqCst);
                panic!("boom: byte counter");
            }
        }));
    })
    .await;
    for m in &p.managers {
        m.RegisterSingleHandler(handlerTest, Arc::new(|b: Vec<u8>| (Some(b), None)), &[]).unwrap();
    }
    wait_connected(&p, 10).await;
    let conn = p.managers[0].Connection(&p.hosts[1]).unwrap();
    assert_eq!(conn.Request(Ctx::background(), handlerTest, b"before").await.unwrap(), b"before");

    // the next frame read on either side trips the counter once
    armed.store(true, Ordering::SeqCst);
    let _ = conn.Request(Ctx::background(), handlerTest, b"trip").await;
    assert_eq!(fired.load(Ordering::SeqCst), 1, "the counter ran and panicked exactly once");

    // the panic was caught in the read loop: the pair finds its way back and serves again
    let ctx = Ctx::background().with_timeout(Duration::from_secs(20));
    conn.WaitForConnect(ctx).await.unwrap();
    let mut answered = false;
    for _ in 0..200 {
        if let Ok(b) = conn.Request(Ctx::background().with_timeout(Duration::from_secs(2)), handlerTest, b"after").await {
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
        o.AuthToken = Some(Arc::new(move |tok: &str| {
            if armed.swap(false, Ordering::SeqCst) {
                tripped.fetch_add(1, Ordering::SeqCst);
                panic!("boom: token validator");
            }
            dummyTokenValidate(tok)
        }));
    })
    .await;
    // the first connect attempt hits the panic inside the guarded upgrade handler; the dialer retries by itself
    wait_connected(&p, 30).await;
    assert_eq!(tripped.load(Ordering::SeqCst), 1);
    for m in &p.managers {
        m.RegisterSingleHandler(handlerTest, Arc::new(|b: Vec<u8>| (Some(b), None)), &[]).unwrap();
    }
    let conn = p.managers[0].Connection(&p.hosts[1]).unwrap();
    assert_eq!(conn.Request(Ctx::background(), handlerTest, b"ok").await.unwrap(), b"ok");
    p.close();
}
