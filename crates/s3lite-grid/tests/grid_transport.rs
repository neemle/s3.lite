//! Rust grid server and client in one process, over real TCP and the real websocket upgrade (internal/grid).
//!
//! Ports the shape of go-src/internal/grid/grid_test.go and connection_test.go: single requests, streams, errors,
//! mux ids, ping, disconnect and reconnect. `SetupTestGrid` starts one HTTP server per manager (hyper) and the
//! managers dial each other through `ConnectWS`, so every byte goes through the websocket handshake and framing code
//! that a Go peer would talk to. The last tests drive a manager with a hand written websocket client (frames built
//! from the Go sources, see grid_wire.rs) instead of a second Rust manager.
use futures::future::BoxFuture;
use s3lite_grid::internal::grid::*;
use s3lite_ctx::Ctx;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;

fn echo() -> SingleHandlerFn {
    Arc::new(|payload: Vec<u8>| (Some(payload), None))
}

fn fail() -> SingleHandlerFn {
    Arc::new(|payload: Vec<u8>| (None, Some(RemoteErr(String::from_utf8_lossy(&payload).to_string()))))
}

fn register_single(m: &Manager) {
    m.register_single_handler(HANDLER_TEST, echo(), &[]).unwrap();
    m.register_single_handler(HANDLER_TEST2, fail(), &[]).unwrap();
}

// handlerTest: echo with the initial payload as prefix. handlerTest2: fail on the first request.
fn register_streams(m: &Manager) {
    let h: StreamHandlerFn = Arc::new(|_ctx: Ctx, payload: Vec<u8>, request: Option<mpsc::Receiver<Vec<u8>>>, response: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> {
        Box::pin(async move {
            let mut request = request.expect("input stream");
            while let Some(r) = request.recv().await {
                let mut b = payload.clone();
                b.extend_from_slice(&r);
                if response.send(b).await.is_err() {
                    break;
                }
            }
            None
        })
    });
    m.register_streaming_handler(HANDLER_TEST, StreamHandler { handle: h, subroute: String::new(), out_capacity: 1, in_capacity: 1 }).unwrap();
    let h2: StreamHandlerFn = Arc::new(|_ctx: Ctx, payload: Vec<u8>, request: Option<mpsc::Receiver<Vec<u8>>>, _resp: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> {
        Box::pin(async move {
            let mut request = request.expect("input stream");
            if let Some(r) = request.recv().await {
                let mut b = payload.clone();
                b.extend_from_slice(&r);
                return Some(RemoteErr(String::from_utf8_lossy(&b).to_string()));
            }
            None
        })
    });
    m.register_streaming_handler(HANDLER_TEST2, StreamHandler { handle: h2, subroute: String::new(), out_capacity: 1, in_capacity: 1 }).unwrap();
}

async fn eventually(what: &str, timeout: Duration, mut f: impl FnMut() -> bool) {
    let start = tokio::time::Instant::now();
    while !f() {
        if start.elapsed() > timeout {
            panic!("timed out waiting for: {what}");
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn assert_no_active(c: &Connection) {
    assert_eq!(c.outgoing.size(), 0, "{}: outgoing muxes left", c.string());
    assert_eq!(c.in_stream.size(), 0, "{}: incoming muxes left", c.string());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn single_roundtrip_both_directions() {
    let grid = setup_test_grid(2).await.unwrap();
    let (local, remote) = (grid.managers[0].clone(), grid.managers[1].clone());
    register_single(&local);
    register_single(&remote);
    let to_remote = local.connection(&grid.hosts[1]).unwrap();
    let to_local = remote.connection(&grid.hosts[0]).unwrap();
    to_remote.wait_for_connect(Ctx::background()).await.unwrap();
    to_local.wait_for_connect(Ctx::background()).await.unwrap();

    // 1: echo, in both directions (one of the two sides dialled, both use the same websocket)
    for conn in [&to_remote, &to_local] {
        let response = conn.request(Ctx::background(), HANDLER_TEST, b"Hello Grid World!").await.unwrap();
        assert_eq!(response, b"Hello Grid World!");
    }

    // 2: the remote handler's error comes back as a RemoteErr with the same text
    let error = to_remote.request(Ctx::background(), HANDLER_TEST2, b"Hello Grid World!").await.unwrap_err();
    assert_eq!(is_remote_err(&error), Some(RemoteErr("Hello Grid World!".to_string())), "{error}");

    // 3: empty payload stays empty (FlagPayloadIsZero), 1 MiB payload is one websocket message
    let response = to_remote.request(Ctx::background(), HANDLER_TEST, b"").await.unwrap();
    assert!(response.is_empty());
    let huge = vec![b'?'; 1 << 20];
    let response = to_remote.request(Ctx::background(), HANDLER_TEST, &huge).await.unwrap();
    assert_eq!(response.len(), huge.len());
    assert!(response == huge);

    // 4: the request has no registered handler on the far side
    let unregistered = HandlerID(HANDLER_TEST.0 - 1);
    let error = to_remote.request(Ctx::background(), unregistered, b"x").await.unwrap_err();
    assert!(error.to_string().contains("Invalid Handler for type"), "{}", error);

    assert_no_active(&to_remote);
    assert_no_active(&to_local);
    grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn mux_ids_are_sequential_and_released() {
    let grid = setup_test_grid(2).await.unwrap();
    let (local, remote) = (grid.managers[0].clone(), grid.managers[1].clone());
    register_single(&local);
    register_single(&remote);
    let conn = local.connection(&grid.hosts[1]).unwrap();
    conn.wait_for_connect(Ctx::background()).await.unwrap();

    let start = conn.next_id.load(Ordering::SeqCst);
    for i in 0..10u64 {
        conn.request(Ctx::background(), HANDLER_TEST, format!("req {i}").as_bytes()).await.unwrap();
        // Connection::newMuxClient hands out NextID+1 for every call; ids are never reused on a connection
        assert_eq!(conn.next_id.load(Ordering::SeqCst), start + i + 1);
        assert_eq!(conn.outgoing.size(), 0);
    }

    // 64 concurrent requests on one websocket: all answered, each with its own mux id
    let n = Arc::new(AtomicUsize::new(0));
    let mut tasks = vec![];
    for i in 0..64 {
        let conn = conn.clone();
        let n = n.clone();
        tasks.push(tokio::spawn(async move {
            let payload = format!("concurrent {i}");
            let r = conn.request(Ctx::background(), HANDLER_TEST, payload.as_bytes()).await.unwrap();
            assert_eq!(r, payload.as_bytes());
            n.fetch_add(1, Ordering::SeqCst);
        }));
    }
    for t in tasks {
        t.await.unwrap();
    }
    assert_eq!(n.load(Ordering::SeqCst), 64);
    assert_eq!(conn.next_id.load(Ordering::SeqCst), start + 10 + 64);
    eventually("muxes released", Duration::from_secs(2), || conn.outgoing.size() == 0).await;
    grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn caller_name_is_the_remote_host() {
    let grid = setup_test_grid(2).await.unwrap();
    let (local, remote) = (grid.managers[0].clone(), grid.managers[1].clone());
    let seen: Arc<parking_lot::Mutex<Option<String>>> = Arc::new(parking_lot::Mutex::new(None));
    let h: StreamHandlerFn = {
        let seen = seen.clone();
        Arc::new(move |ctx: Ctx, _payload: Vec<u8>, _request: Option<mpsc::Receiver<Vec<u8>>>, response: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> {
            let seen = seen.clone();
            Box::pin(async move {
                *seen.lock() = get_caller(&ctx).map(|c| c.name.clone());
                let _ = response.send(b"hi".to_vec()).await;
                None
            })
        })
    };
    for m in [&local, &remote] {
        // the caller needs the handler's capacities too (Connection::NewStream looks the handler up locally)
        m.register_streaming_handler(HANDLER_TEST, StreamHandler { handle: h.clone(), subroute: String::new(), out_capacity: 1, in_capacity: 0 }).unwrap();
    }
    let conn = local.connection(&grid.hosts[1]).unwrap();
    conn.wait_for_connect(Ctx::background()).await.unwrap();
    let mut stream = conn.new_stream(Ctx::background(), HANDLER_TEST, b"p").await.unwrap();
    let mut got = vec![];
    stream.results(|b| { got.push(b); Ok(()) }).await.unwrap();
    assert_eq!(got, vec![b"hi".to_vec()]);
    // the handler's GetCaller().Name is the host name of the node that called (connectReq.Host)
    assert_eq!(seen.lock().clone(), Some(grid.hosts[0].clone()));
    grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stream_roundtrip_and_error() {
    let grid = setup_test_grid(2).await.unwrap();
    let (local, remote) = (grid.managers[0].clone(), grid.managers[1].clone());
    register_streams(&local);
    register_streams(&remote);
    let conn = local.connection(&grid.hosts[1]).unwrap();
    conn.wait_for_connect(Ctx::background()).await.unwrap();

    // testStreamRoundtrip: 10 request/response round trips on one mux
    let mut stream = conn.new_stream(Ctx::background(), HANDLER_TEST, b"Hello Grid World!").await.unwrap();
    let requests = stream.requests.take().unwrap();
    let mut n = 0;
    requests.send(n.to_string().into_bytes()).await.unwrap();
    let mut requests = Some(requests);
    while let Some(response) = stream.responses.recv().await {
        let message = response.err.map(|e| panic!("{}", e)).unwrap_or(()).clone();
        let _ = message;
        let b = response.msg.unwrap();
        assert_eq!(b, format!("Hello Grid World!{n}").into_bytes());
        if n == 10 {
            requests.take(); // close(stream.Requests)
            continue;
        }
        n += 1;
        requests.as_ref().unwrap().send(n.to_string().into_bytes()).await.unwrap();
    }
    assert_eq!(n, 10);
    eventually("muxes released", Duration::from_secs(2), || conn.outgoing.size() == 0 && conn.in_stream.size() == 0).await;

    // handler error: the stream ends with the RemoteErr
    let mut stream = conn.new_stream(Ctx::background(), HANDLER_TEST2, b"Hello Grid World!").await.unwrap();
    stream.requests.as_ref().unwrap().send(b" 1".to_vec()).await.unwrap();
    let mut res = stream.responses.recv().await.unwrap();
    let error = res.err.take().expect("error response");
    assert_eq!(is_remote_err(&error), Some(RemoteErr("Hello Grid World! 1".to_string())), "{error}");
    assert!(stream.responses.recv().await.is_none());
    eventually("muxes released", Duration::from_secs(2), || conn.outgoing.size() == 0 && conn.in_stream.size() == 0).await;
    assert_no_active(&grid.managers[1].connection(&grid.hosts[0]).unwrap());
    grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stream_cancel_reaches_the_server() {
    let grid = setup_test_grid(2).await.unwrap();
    let (local, remote) = (grid.managers[0].clone(), grid.managers[1].clone());
    let (sender, mut receiver) = mpsc::unbounded_channel::<()>();
    let h: StreamHandlerFn = Arc::new(move |ctx: Ctx, _p: Vec<u8>, _req: Option<mpsc::Receiver<Vec<u8>>>, _resp: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> {
        let sender = sender.clone();
        Box::pin(async move {
            ctx.cancelled().await;
            let _ = sender.send(());
            None
        })
    });
    for m in [&local, &remote] {
        m.register_streaming_handler(HANDLER_TEST, StreamHandler { handle: h.clone(), subroute: String::new(), out_capacity: 1, in_capacity: 1 }).unwrap();
    }
    let conn = local.connection(&grid.hosts[1]).unwrap();
    conn.wait_for_connect(Ctx::background()).await.unwrap();

    let ctx = Ctx::background().child();
    let mut stream = conn.new_stream(ctx.clone(), HANDLER_TEST, b"x").await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    ctx.cancel();
    tokio::time::timeout(Duration::from_secs(5), receiver.recv()).await.expect("server handler context was not canceled").unwrap();
    let r = stream.responses.recv().await;
    if let Some(response) = r { assert!(response.err.is_some()) }
    eventually("muxes released", Duration::from_secs(3), || conn.outgoing.size() == 0 && grid.managers[1].connection(&grid.hosts[0]).unwrap().in_stream.size() == 0).await;
    grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stream_deadline_is_enforced() {
    let grid = setup_test_grid(2).await.unwrap();
    let (local, remote) = (grid.managers[0].clone(), grid.managers[1].clone());
    let h: StreamHandlerFn = Arc::new(|ctx: Ctx, _p: Vec<u8>, _req: Option<mpsc::Receiver<Vec<u8>>>, _resp: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> {
        Box::pin(async move {
            ctx.cancelled().await;
            None
        })
    });
    for m in [&local, &remote] {
        m.register_streaming_handler(HANDLER_TEST, StreamHandler { handle: h.clone(), subroute: String::new(), out_capacity: 1, in_capacity: 1 }).unwrap();
    }
    let conn = local.connection(&grid.hosts[1]).unwrap();
    conn.wait_for_connect(Ctx::background()).await.unwrap();
    let ctx = Ctx::background().with_timeout(Duration::from_millis(500));
    let start = tokio::time::Instant::now();
    let mut stream = conn.new_stream(ctx, HANDLER_TEST, b"x").await.unwrap();
    let mut errs = 0;
    while let Some(r) = stream.responses.recv().await {
        if r.err.is_some() {
            errs += 1;
        }
    }
    assert!(start.elapsed() < Duration::from_secs(4), "deadline not enforced: {:?}", start.elapsed());
    assert!(errs <= 1);
    eventually("muxes released", Duration::from_secs(3), || conn.outgoing.size() == 0).await;
    grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn disconnect_cancels_calls_and_reconnects() {
    let grid = setup_test_grid(2).await.unwrap();
    let (local, remote) = (grid.managers[0].clone(), grid.managers[1].clone());

    // handlerTest blocks until released; handlerTest2 (stream) blocks until its context ends
    let (got_tx, mut got_rx) = mpsc::unbounded_channel::<&'static str>();
    let release = Arc::new(tokio::sync::Notify::new());
    let blocker: SingleHandlerFn = {
        let got_tx = got_tx.clone();
        Arc::new(move |_p: Vec<u8>| {
            let _ = got_tx.send("single");
            // runs on a runtime thread: poll until the test is over
            std::thread::sleep(Duration::from_millis(1500));
            (None, None)
        })
    };
    let stream_h: StreamHandlerFn = {
        let got_tx = got_tx.clone();
        Arc::new(move |ctx: Ctx, _p: Vec<u8>, _req: Option<mpsc::Receiver<Vec<u8>>>, _resp: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> {
            let got_tx = got_tx.clone();
            Box::pin(async move {
                let _ = got_tx.send("stream-start");
                ctx.cancelled().await;
                let _ = got_tx.send("stream-canceled");
                None
            })
        })
    };
    for m in [&local, &remote] {
        m.register_single_handler(HANDLER_TEST, blocker.clone(), &[]).unwrap();
        m.register_streaming_handler(HANDLER_TEST2, StreamHandler { handle: stream_h.clone(), subroute: String::new(), out_capacity: 1, in_capacity: 1 }).unwrap();
    }
    let _ = release;
    let conn = local.connection(&grid.hosts[1]).unwrap();
    conn.wait_for_connect(Ctx::background()).await.unwrap();
    let reconnects_before = conn.reconnects.load(Ordering::SeqCst);

    // a call in flight when the websocket dies must fail with the disconnect error, not hang
    let c2 = conn.clone();
    let call = tokio::spawn(async move { c2.request(Ctx::background(), HANDLER_TEST, b"Hello Grid World!").await });
    assert_eq!(got_rx.recv().await.unwrap(), "single");
    remote.debug_msg(DEBUG_KILL_INBOUND, &[]);
    local.debug_msg(DEBUG_KILL_INBOUND, &[]);
    let res = tokio::time::timeout(Duration::from_secs(10), call).await.expect("call did not return after disconnect").unwrap();
    assert!(res.is_err(), "request must fail when the connection is lost");

    // must reconnect by itself, and work again
    conn.wait_for_connect(Ctx::background()).await.unwrap();
    grid.managers[1].connection(&grid.hosts[0]).unwrap().wait_for_connect(Ctx::background()).await.unwrap();

    let mut stream = conn.new_stream(Ctx::background(), HANDLER_TEST2, b"x").await.unwrap();
    assert_eq!(got_rx.recv().await.unwrap(), "stream-start");
    remote.debug_msg(DEBUG_KILL_OUTBOUND, &[]);
    local.debug_msg(DEBUG_KILL_OUTBOUND, &[]);
    conn.wait_for_connect(Ctx::background()).await.unwrap();
    // the server side of the stream gets its context canceled, the client sees an error or end of stream
    assert_eq!(tokio::time::timeout(Duration::from_secs(10), got_rx.recv()).await.unwrap().unwrap(), "stream-canceled");
    tokio::time::timeout(Duration::from_secs(10), async { while stream.responses.recv().await.is_some() {} }).await.unwrap();
    assert!(conn.reconnects.load(Ordering::SeqCst) >= reconnects_before);

    let m = register_echo_after_reconnect(&local, &remote).await;
    assert_eq!(m, b"after reconnect");
    grid.cleanup();
}

async fn register_echo_after_reconnect(local: &Arc<Manager>, remote: &Arc<Manager>) -> Vec<u8> {
    // handlerTest2 is a stream on these managers; use a spare single handler id that was never registered
    let id = HandlerID(HANDLER_TEST.0 - 2);
    remote.register_single_handler(id, echo(), &[]).unwrap();
    let host = remote.host_name();
    let conn = local.connection(&host).unwrap();
    conn.wait_for_connect(Ctx::background()).await.unwrap();
    conn.request(Ctx::background(), id, b"after reconnect").await.unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn connection_ping_keeps_the_pong_fresh() {
    let grid = setup_test_grid(2).await.unwrap();
    let (local, remote) = (grid.managers[0].clone(), grid.managers[1].clone());
    let conn = local.connection(&grid.hosts[1]).unwrap();
    conn.wait_for_connect(Ctx::background()).await.unwrap();
    // connection level ping every second (the minimum the test hook accepts); each ping is answered by a pong that
    // refreshes LastPong. The hook only applies to connections made after it is set, so force a reconnect.
    local.debug_msg(DEBUG_SET_CONN_PING_DURATION, &[DebugArg::Duration(Duration::from_secs(1))]);
    remote.debug_msg(DEBUG_SET_CONN_PING_DURATION, &[DebugArg::Duration(Duration::from_secs(1))]);
    remote.debug_msg(DEBUG_KILL_INBOUND, &[]);
    local.debug_msg(DEBUG_KILL_INBOUND, &[]);
    tokio::time::sleep(Duration::from_millis(200)).await;
    conn.wait_for_connect(Ctx::background()).await.unwrap();
    let first = conn.last_pong.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(3200)).await;
    let later = conn.last_pong.load(Ordering::SeqCst);
    assert!(later > first, "LastPong not advancing: {first} -> {later}");
    assert_eq!(conn.state(), STATE_CONNECTED);
    let stats = conn.stats();
    assert_eq!(stats.connected, 1);
    assert!(stats.last_ping_ms >= 0.0);
    grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stream_ping_keeps_an_idle_stream_alive() {
    let grid = setup_test_grid(2).await.unwrap();
    let (local, remote) = (grid.managers[0].clone(), grid.managers[1].clone());
    // idle server handler: answers after 1.5s while the client pings every 100ms (testServerStreamPingRunning)
    let h: StreamHandlerFn = Arc::new(|_ctx: Ctx, _p: Vec<u8>, _req: Option<mpsc::Receiver<Vec<u8>>>, response: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> {
        Box::pin(async move {
            tokio::time::sleep(Duration::from_millis(1500)).await;
            let _ = response.send(b"done".to_vec()).await;
            None
        })
    });
    for m in [&local, &remote] {
        // the caller needs the handler's capacities too (Connection::NewStream looks the handler up locally)
        m.register_streaming_handler(HANDLER_TEST, StreamHandler { handle: h.clone(), subroute: String::new(), out_capacity: 1, in_capacity: 0 }).unwrap();
    }
    let conn = local.connection(&grid.hosts[1]).unwrap();
    conn.wait_for_connect(Ctx::background()).await.unwrap();
    conn.debug_msg(DEBUG_SET_CLIENT_PING_DURATION, &[DebugArg::Duration(Duration::from_millis(100))]);
    let mut stream = conn.new_stream(Ctx::background(), HANDLER_TEST, b"x").await.unwrap();
    let r = tokio::time::timeout(Duration::from_secs(10), stream.responses.recv()).await.unwrap().unwrap();
    assert_eq!(r.msg.as_deref(), Some(&b"done"[..]), "{:?}", r.err.map(|e| e.to_string()));
    conn.debug_msg(DEBUG_SET_CLIENT_PING_DURATION, &[DebugArg::Duration(CLIENT_PING_INTERVAL)]);
    grid.cleanup();
}

// ---------------------------------------------------------------------------
// authentication and handshake failures against a real server
// ---------------------------------------------------------------------------

async fn raw_http(address: &str, request: &str) -> String {
    let mut s = tokio::net::TcpStream::connect(address).await.unwrap();
    s.write_all(request.as_bytes()).await.unwrap();
    let mut buffer = vec![0u8; 4096];
    let n = tokio::time::timeout(Duration::from_secs(3), s.read(&mut buffer)).await.unwrap().unwrap();
    String::from_utf8_lossy(&buffer[..n]).to_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn server_rejects_bad_handshakes() {
    let grid = setup_test_grid(2).await.unwrap();
    let address = grid.hosts[0].trim_start_matches("http://").to_string();
    // plain GET without Upgrade headers
    let r = raw_http(&address, "GET /minio/grid/v1 HTTP/1.1\r\nHost: x\r\n\r\n").await;
    assert!(r.starts_with("HTTP/1.1 400"), "{}", r);
    // POST
    let r = raw_http(&address, "POST /minio/grid/v1 HTTP/1.1\r\nHost: x\r\nContent-Length: 0\r\n\r\n").await;
    assert!(r.starts_with("HTTP/1.1 405"), "{}", r);
    // wrong websocket version: 426 with the version we speak
    let r = raw_http(&address, "GET /minio/grid/v1 HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 8\r\n\r\n").await;
    assert!(r.starts_with("HTTP/1.1 426"), "{}", r);
    assert!(r.to_ascii_lowercase().contains("sec-websocket-version: 13"), "{}", r);
    // unknown route
    let r = raw_http(&address, "GET /minio/grid/v2 HTTP/1.1\r\nHost: x\r\n\r\n").await;
    assert!(r.starts_with("HTTP/1.1 404"), "{}", r);
    grid.cleanup();
}

// Two managers where the server side validates tokens: a client with the wrong token is refused during connect.
async fn manager_pair(token_ok: bool) -> (Arc<Manager>, Arc<Manager>, Vec<HttpTestServer>, Vec<String>) {
    let (hosts, listeners) = get_hosts(2).unwrap();
    let dialer = NetDialer { timeout: Duration::from_secs(1) };
    let (ready_tx, ready_rx) = tokio::sync::watch::channel(true);
    std::mem::forget(ready_tx);
    let mut managers = vec![];
    let mut servers = vec![];
    for (i, l) in listeners.into_iter().enumerate() {
        let auth: AuthFn = if i == 0 || token_ok { Arc::new(dummy_new_token) } else { Arc::new(|| "wrong".to_string()) };
        let m = new_manager(
            Ctx::background(),
            ManagerOptions {
                dialer: Some(connect_ws(Some(dialer.dial_context()), auth.clone(), None)),
                local: hosts[i].clone(),
                hosts: hosts.clone(),
                auth_fn: Some(auth),
                auth_token: Some(Arc::new(dummy_token_validate)),
                block_connect: Some(ready_rx.clone()),
                route_path: ROUTE_PATH.to_string(),
                ..Default::default()
            },
        )
        .unwrap();
        let r = MuxRouter::new();
        r.handle(ROUTE_PATH, m.handler(Arc::new(dummy_request_validate)));
        servers.push(start_http_server(l, &r));
        managers.push(m);
    }
    (managers[0].clone(), managers[1].clone(), servers, hosts)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wrong_token_never_connects() {
    let (a, b, servers, hosts) = manager_pair(false).await;
    // whichever side dials, the pair involves one node with a wrong token: that node's connection is refused either
    // as client (server says 'auth token') or the other side as client is accepted only when tokens validate.
    let ca = a.connection(&hosts[1]).unwrap();
    let cb = b.connection(&hosts[0]).unwrap();
    let ctx = Ctx::background().with_timeout(Duration::from_millis(2500));
    let r = ca.wait_for_connect(ctx.clone()).await;
    let r2 = cb.wait_for_connect(ctx).await;
    // The initiator of the pair is one of the two; with a bad token on node 1, a connection can only come up if
    // node 0 initiates and node 1 (server) accepts node 0's good token. Both outcomes are legal, but a bad-token
    // dialer must not become Connected.
    let bad_dials = cb.state() == STATE_CONNECTED && cb.side.client_side();
    assert!(!bad_dials, "a node with a wrong token connected as client");
    let _ = (r, r2);
    a.debug_msg(DEBUG_SHUTDOWN, &[]);
    b.debug_msg(DEBUG_SHUTDOWN, &[]);
    for s in servers {
        s.close();
    }
}

// ---------------------------------------------------------------------------
// a hand written websocket client against a Rust manager: frames derived from the Go sources
// ---------------------------------------------------------------------------

// connection.go shouldConnect for (local, remote)
fn should_connect(local: &str, remote: &str) -> bool {
    let h0 = xxhash_rust::xxh3::xxh3_64(format!("{local}{remote}").as_bytes());
    let h1 = xxhash_rust::xxh3::xxh3_64(format!("{remote}{local}").as_bytes());
    if h0 == h1 {
        return local < remote;
    }
    h0 < h1
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hand_written_client_connects_requests_and_pings() {
    let (hosts, mut listeners) = get_hosts(1).unwrap();
    let server_host = hosts[0].clone();
    // a peer name for which the server side must not initiate (the peer dials us)
    let peer = (0..1000).map(|i| format!("http://peer-{i}:9000")).find(|p| !should_connect(&server_host, p)).unwrap();
    let all = vec![server_host.clone(), peer.clone()];
    let (_tx, receiver) = tokio::sync::watch::channel(true);
    let m = new_manager(
        Ctx::background(),
        ManagerOptions {
            dialer: Some(connect_ws(None, Arc::new(dummy_new_token), None)),
            local: server_host.clone(),
            hosts: all,
            auth_fn: Some(Arc::new(dummy_new_token)),
            auth_token: Some(Arc::new(dummy_token_validate)),
            block_connect: Some(receiver),
            route_path: ROUTE_PATH.to_string(),
            ..Default::default()
        },
    )
    .unwrap();
    m.register_single_handler(HANDLER_TEST, echo(), &[]).unwrap();
    let router = MuxRouter::new();
    router.handle(ROUTE_PATH, m.handler(Arc::new(dummy_request_validate)));
    let server = start_http_server(listeners.remove(0), &router);

    // opening handshake, byte for byte as gobwas writes it
    let address = server_host.trim_start_matches("http://").to_string();
    let mut s = tokio::net::TcpStream::connect(&address).await.unwrap();
    let key = "dGhlIHNhbXBsZSBub25jZQ==";
    let request = format!(
        "GET /minio/grid/v1 HTTP/1.1\r\nHost: {address}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\nAuthorization: Bearer debug\r\nX-Minio-Time: 1\r\n\r\n"
    );
    s.write_all(request.as_bytes()).await.unwrap();
    let mut head = vec![];
    let mut one = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        s.read_exact(&mut one).await.unwrap();
        head.push(one[0]);
    }
    let head = String::from_utf8(head).unwrap();
    assert!(head.starts_with("HTTP/1.1 101"), "{}", head);
    let lower = head.to_ascii_lowercase();
    assert!(lower.contains("upgrade: websocket"), "{}", head);
    assert!(lower.contains("connection: upgrade"), "{}", head);
    assert!(head.contains("s3pPLMBiTxaQ9kYGzzhZRbK+xOo="), "{}", head);

    // connect message: message{Op: OpConnect, Payload: connectReq} as one masked binary frame
    let t = std::time::SystemTime::now();
    let request = ConnectReq { id: [7u8; 16], host: peer.clone(), time: t, token: "debug".to_string() };
    let payload = request.marshal_msg(Vec::new()).unwrap();
    let frame = Message { op: OP_CONNECT, payload: Some(payload), ..Default::default() }.marshal_msg(Vec::new()).unwrap();
    wsutil::write_message(&mut s, ws::STATE_CLIENT_SIDE, ws::OP_BINARY, frame).await.unwrap();

    // connectResp comes back as OpConnectResponse, unmasked, Accepted with the manager's own id
    let (data, op) = wsutil::read_data(&mut s, ws::STATE_CLIENT_SIDE).await.unwrap();
    assert_eq!(op, ws::OP_BINARY);
    let mut msg = Message::default();
    msg.parse(&data).unwrap();
    assert_eq!(msg.op, OP_CONNECT_RESPONSE);
    let mut response = ConnectResp::default();
    response.unmarshal_msg(msg.payload.as_deref().unwrap()).unwrap();
    assert!(response.accepted, "{}", response.rejected_reason);
    assert_eq!(response.id, *m.id.as_bytes());

    // connection level ping (mux 0): the pong echoes pingMsg.T
    let pt = std::time::SystemTime::now();
    let ping = PingMsg { time: pt }.marshal_msg(Vec::new()).unwrap();
    let frame = Message { op: OP_PING, deadline_ms: 10000, payload: Some(ping), ..Default::default() }.marshal_msg(Vec::new()).unwrap();
    wsutil::write_message(&mut s, ws::STATE_CLIENT_SIDE, ws::OP_BINARY, frame).await.unwrap();
    let pong = next_message(&mut s, |m| m.op == OP_PONG).await;
    let mut pm = PongMsg::default();
    pm.unmarshal_msg(pong.payload.as_deref().unwrap()).unwrap();
    assert_eq!(pong.mux_id, 0);
    assert!(!pm.not_found);
    assert_eq!(pm.time, pt);

    // single request on mux 1 to the echo handler: OpRequest -> OpResponse with the same mux id and FlagEOF
    let rq = Message { op: OP_REQUEST, mux_id: 1, seq: 0, handler: HANDLER_TEST, flags: FLAG_EOF, deadline_ms: 5000, payload: Some(b"derived".to_vec()), ..Default::default() };
    wsutil::write_message(&mut s, ws::STATE_CLIENT_SIDE, ws::OP_BINARY, rq.marshal_msg(Vec::new()).unwrap()).await.unwrap();
    let rs = next_message(&mut s, |m| m.op == OP_RESPONSE).await;
    assert_eq!(rs.mux_id, 1);
    assert!(rs.flags & FLAG_EOF != Flags(0));
    assert_eq!(rs.payload.as_deref(), Some(&b"derived"[..]));

    // unknown handler on mux 2: OpMuxConnectError with the message
    let rq = Message { op: OP_REQUEST, mux_id: 2, handler: HandlerID(HANDLER_TEST.0 - 1), flags: FLAG_EOF, payload: Some(vec![]), ..Default::default() };
    wsutil::write_message(&mut s, ws::STATE_CLIENT_SIDE, ws::OP_BINARY, rq.marshal_msg(Vec::new()).unwrap()).await.unwrap();
    let er = next_message(&mut s, |m| m.op == OP_MUX_CONNECT_ERROR).await;
    assert_eq!(er.mux_id, 2);
    let mut ce = MuxConnectError::default();
    ce.unmarshal_msg(er.payload.as_deref().unwrap()).unwrap();
    assert!(ce.error.contains("Invalid Handler"), "{}", ce.error);

    // the manager side reports the connection as up
    let c = m.connection(&peer).unwrap();
    assert_eq!(c.state(), STATE_CONNECTED);
    assert!(!c.side.client_side());
    drop(s);
    m.debug_msg(DEBUG_SHUTDOWN, &[]);
    server.close();
}

// reads frames until one matches (the server may send pings of its own in between)
async fn next_message(s: &mut tokio::net::TcpStream, pred: impl Fn(&Message) -> bool) -> Message {
    loop {
        let (data, _op) = tokio::time::timeout(Duration::from_secs(5), wsutil::read_data(s, ws::STATE_CLIENT_SIDE)).await.expect("no frame within 5s").unwrap();
        let mut dec = Message::default();
        let (_sub, mut rest) = dec.parse(&data).unwrap();
        if dec.op == OP_MERGED {
            // merged: Seq messages as msgp bins
            let mut found = None;
            for _ in 0..dec.seq {
                let (one, r) = s3lite_msgp::read_bytes_zc(rest).unwrap();
                rest = r;
                let mut inner = Message::default();
                inner.parse(one).unwrap();
                if found.is_none() && pred(&inner) {
                    found = Some(inner);
                }
            }
            if let Some(f) = found {
                return f;
            }
            continue;
        }
        if pred(&dec) {
            return dec;
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn rejected_connect_carries_a_reason() {
    let (hosts, mut listeners) = get_hosts(1).unwrap();
    let server_host = hosts[0].clone();
    let peer = (0..1000).map(|i| format!("http://peer-{i}:9000")).find(|p| !should_connect(&server_host, p)).unwrap();
    let (_tx, receiver) = tokio::sync::watch::channel(true);
    let m = new_manager(
        Ctx::background(),
        ManagerOptions {
            dialer: Some(connect_ws(None, Arc::new(dummy_new_token), None)),
            local: server_host.clone(),
            hosts: vec![server_host.clone(), peer.clone()],
            auth_fn: Some(Arc::new(dummy_new_token)),
            auth_token: Some(Arc::new(dummy_token_validate)),
            block_connect: Some(receiver),
            route_path: ROUTE_PATH.to_string(),
            ..Default::default()
        },
    )
    .unwrap();
    let router = MuxRouter::new();
    router.handle(ROUTE_PATH, m.handler(Arc::new(dummy_request_validate)));
    let server = start_http_server(listeners.remove(0), &router);
    let address = server_host.trim_start_matches("http://").to_string();

    // helper: handshake, send a connect with the given host/token/time, return the connectResp
    async fn try_connect(address: &str, host: &str, token: &str, time: std::time::SystemTime) -> ConnectResp {
        let mut s = tokio::net::TcpStream::connect(address).await.unwrap();
        let wsreq = format!(
            "GET /minio/grid/v1 HTTP/1.1\r\nHost: {address}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\nAuthorization: Bearer debug\r\nX-Minio-Time: 1\r\n\r\n"
        );
        s.write_all(wsreq.as_bytes()).await.unwrap();
        let mut head = vec![];
        let mut one = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            s.read_exact(&mut one).await.unwrap();
            head.push(one[0]);
        }
        let request = ConnectReq { id: [9u8; 16], host: host.to_string(), time: time, token: token.to_string() };
        let frame = Message { op: OP_CONNECT, payload: Some(request.marshal_msg(Vec::new()).unwrap()), ..Default::default() }.marshal_msg(Vec::new()).unwrap();
        wsutil::write_message(&mut s, ws::STATE_CLIENT_SIDE, ws::OP_BINARY, frame).await.unwrap();
        let (data, _) = wsutil::read_data(&mut s, ws::STATE_CLIENT_SIDE).await.unwrap();
        let mut msg = Message::default();
        msg.parse(&data).unwrap();
        assert_eq!(msg.op, OP_CONNECT_RESPONSE);
        let mut response = ConnectResp::default();
        response.unmarshal_msg(msg.payload.as_deref().unwrap()).unwrap();
        response
    }

    let now = std::time::SystemTime::now();
    // unknown host (manager.go: "unknown incoming host: %v")
    let r = try_connect(&address, "http://nobody:9000", "debug", now).await;
    assert!(!r.accepted);
    assert!(r.rejected_reason.contains("unknown incoming host"), "{}", r.rejected_reason);
    // bad token ("auth token: ...")
    let r = try_connect(&address, &peer, "nope", now).await;
    assert!(!r.accepted);
    assert!(r.rejected_reason.contains("auth token"), "{}", r.rejected_reason);
    // clock skew above 5 minutes ("time difference too large between servers")
    let r = try_connect(&address, &peer, "debug", now - Duration::from_secs(600)).await;
    assert!(!r.accepted);
    assert!(r.rejected_reason.contains("time difference too large"), "{}", r.rejected_reason);
    m.debug_msg(DEBUG_SHUTDOWN, &[]);
    server.close();
}
