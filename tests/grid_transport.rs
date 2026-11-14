//! Rust grid server and client in one process, over real TCP and the real websocket upgrade (internal/grid).
//!
//! Ports the shape of go-src/internal/grid/grid_test.go and connection_test.go: single requests, streams, errors,
//! mux ids, ping, disconnect and reconnect. `SetupTestGrid` starts one HTTP server per manager (hyper) and the
//! managers dial each other through `ConnectWS`, so every byte goes through the websocket handshake and framing code
//! that a Go peer would talk to. The last tests drive a manager with a hand written websocket client (frames built
//! from the Go sources, see grid_wire.rs) instead of a second Rust manager.
use futures::future::BoxFuture;
use s3lite::internal::grid::*;
use s3lite::vendor::context::Context;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;

fn echo() -> SingleHandlerFn {
    Arc::new(|payload: Vec<u8>| (Some(payload.clone()), None))
}

fn fail() -> SingleHandlerFn {
    Arc::new(|payload: Vec<u8>| (None, Some(RemoteErr(String::from_utf8_lossy(&payload).to_string()))))
}

fn register_single(m: &Manager) {
    m.RegisterSingleHandler(handlerTest, echo(), &[]).unwrap();
    m.RegisterSingleHandler(handlerTest2, fail(), &[]).unwrap();
}

// handlerTest: echo with the initial payload as prefix. handlerTest2: fail on the first request.
fn register_streams(m: &Manager) {
    let h: StreamHandlerFn = Arc::new(|ctx: Context, payload: Vec<u8>, request: Option<mpsc::Receiver<Vec<u8>>>, resp: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> {
        Box::pin(async move {
            let mut request = request.expect("input stream");
            while let Some(r) = request.recv().await {
                let mut b = payload.clone();
                b.extend_from_slice(&r);
                if resp.send(b).await.is_err() {
                    break;
                }
            }
            None
        })
    });
    m.RegisterStreamingHandler(handlerTest, StreamHandler { Handle: h, Subroute: String::new(), OutCapacity: 1, InCapacity: 1 }).unwrap();
    let h2: StreamHandlerFn = Arc::new(|_ctx: Context, payload: Vec<u8>, request: Option<mpsc::Receiver<Vec<u8>>>, _resp: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> {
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
    m.RegisterStreamingHandler(handlerTest2, StreamHandler { Handle: h2, Subroute: String::new(), OutCapacity: 1, InCapacity: 1 }).unwrap();
}

async fn eventually(what: &str, timeout: Duration, mut f: impl FnMut() -> bool) {
    let start = tokio::time::Instant::now();
    while !f() {
        if start.elapsed() > timeout {
            panic!("timed out waiting for: {}", what);
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn assert_no_active(c: &Connection) {
    assert_eq!(c.outgoing.Size(), 0, "{}: outgoing muxes left", c.String());
    assert_eq!(c.inStream.Size(), 0, "{}: incoming muxes left", c.String());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn single_roundtrip_both_directions() {
    let grid = SetupTestGrid(2).await.unwrap();
    let (local, remote) = (grid.Managers[0].clone(), grid.Managers[1].clone());
    register_single(&local);
    register_single(&remote);
    let to_remote = local.Connection(&grid.Hosts[1]).unwrap();
    let to_local = remote.Connection(&grid.Hosts[0]).unwrap();
    to_remote.WaitForConnect(Context::Background()).await.unwrap();
    to_local.WaitForConnect(Context::Background()).await.unwrap();

    // 1: echo, in both directions (one of the two sides dialled, both use the same websocket)
    for conn in [&to_remote, &to_local] {
        let resp = conn.Request(Context::Background(), handlerTest, b"Hello Grid World!").await.unwrap();
        assert_eq!(resp, b"Hello Grid World!");
    }

    // 2: the remote handler's error comes back as a RemoteErr with the same text
    let err = to_remote.Request(Context::Background(), handlerTest2, b"Hello Grid World!").await.unwrap_err();
    assert_eq!(IsRemoteErr(&err), Some(RemoteErr("Hello Grid World!".to_string())), "{}", err);

    // 3: empty payload stays empty (FlagPayloadIsZero), 1 MiB payload is one websocket message
    let resp = to_remote.Request(Context::Background(), handlerTest, b"").await.unwrap();
    assert!(resp.is_empty());
    let huge = vec![b'?'; 1 << 20];
    let resp = to_remote.Request(Context::Background(), handlerTest, &huge).await.unwrap();
    assert_eq!(resp.len(), huge.len());
    assert!(resp == huge);

    // 4: the request has no registered handler on the far side
    let unregistered = HandlerID(handlerTest.0 - 1);
    let err = to_remote.Request(Context::Background(), unregistered, b"x").await.unwrap_err();
    assert!(err.to_string().contains("Invalid Handler for type"), "{}", err);

    assert_no_active(&to_remote);
    assert_no_active(&to_local);
    grid.Cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn mux_ids_are_sequential_and_released() {
    let grid = SetupTestGrid(2).await.unwrap();
    let (local, remote) = (grid.Managers[0].clone(), grid.Managers[1].clone());
    register_single(&local);
    register_single(&remote);
    let conn = local.Connection(&grid.Hosts[1]).unwrap();
    conn.WaitForConnect(Context::Background()).await.unwrap();

    let start = conn.NextID.load(Ordering::SeqCst);
    for i in 0..10u64 {
        conn.Request(Context::Background(), handlerTest, format!("req {}", i).as_bytes()).await.unwrap();
        // Connection::newMuxClient hands out NextID+1 for every call; ids are never reused on a connection
        assert_eq!(conn.NextID.load(Ordering::SeqCst), start + i + 1);
        assert_eq!(conn.outgoing.Size(), 0);
    }

    // 64 concurrent requests on one websocket: all answered, each with its own mux id
    let n = Arc::new(AtomicUsize::new(0));
    let mut tasks = vec![];
    for i in 0..64 {
        let conn = conn.clone();
        let n = n.clone();
        tasks.push(tokio::spawn(async move {
            let payload = format!("concurrent {}", i);
            let r = conn.Request(Context::Background(), handlerTest, payload.as_bytes()).await.unwrap();
            assert_eq!(r, payload.as_bytes());
            n.fetch_add(1, Ordering::SeqCst);
        }));
    }
    for t in tasks {
        t.await.unwrap();
    }
    assert_eq!(n.load(Ordering::SeqCst), 64);
    assert_eq!(conn.NextID.load(Ordering::SeqCst), start + 10 + 64);
    eventually("muxes released", Duration::from_secs(2), || conn.outgoing.Size() == 0).await;
    grid.Cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn caller_name_is_the_remote_host() {
    let grid = SetupTestGrid(2).await.unwrap();
    let (local, remote) = (grid.Managers[0].clone(), grid.Managers[1].clone());
    let seen: Arc<parking_lot::Mutex<Option<String>>> = Arc::new(parking_lot::Mutex::new(None));
    let h: StreamHandlerFn = {
        let seen = seen.clone();
        Arc::new(move |ctx: Context, _payload: Vec<u8>, request: Option<mpsc::Receiver<Vec<u8>>>, resp: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> {
            let seen = seen.clone();
            Box::pin(async move {
                *seen.lock() = GetCaller(&ctx).map(|c| c.Name.clone());
                let _ = resp.send(b"hi".to_vec()).await;
                None
            })
        })
    };
    for m in [&local, &remote] {
        // the caller needs the handler's capacities too (Connection::NewStream looks the handler up locally)
        m.RegisterStreamingHandler(handlerTest, StreamHandler { Handle: h.clone(), Subroute: String::new(), OutCapacity: 1, InCapacity: 0 }).unwrap();
    }
    let conn = local.Connection(&grid.Hosts[1]).unwrap();
    conn.WaitForConnect(Context::Background()).await.unwrap();
    let mut stream = conn.NewStream(Context::Background(), handlerTest, b"p").await.unwrap();
    let mut got = vec![];
    stream.Results(|b| { got.push(b); Ok(()) }).await.unwrap();
    assert_eq!(got, vec![b"hi".to_vec()]);
    // the handler's GetCaller().Name is the host name of the node that called (connectReq.Host)
    assert_eq!(seen.lock().clone(), Some(grid.Hosts[0].clone()));
    grid.Cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stream_roundtrip_and_error() {
    let grid = SetupTestGrid(2).await.unwrap();
    let (local, remote) = (grid.Managers[0].clone(), grid.Managers[1].clone());
    register_streams(&local);
    register_streams(&remote);
    let conn = local.Connection(&grid.Hosts[1]).unwrap();
    conn.WaitForConnect(Context::Background()).await.unwrap();

    // testStreamRoundtrip: 10 request/response round trips on one mux
    let mut stream = conn.NewStream(Context::Background(), handlerTest, b"Hello Grid World!").await.unwrap();
    let requests = stream.Requests.take().unwrap();
    let mut n = 0;
    requests.send(n.to_string().into_bytes()).await.unwrap();
    let mut requests = Some(requests);
    while let Some(resp) = stream.responses.recv().await {
        let msg = resp.Err.map(|e| panic!("{}", e)).unwrap_or(()).clone();
        let _ = msg;
        let b = resp.Msg.unwrap();
        assert_eq!(b, format!("Hello Grid World!{}", n).into_bytes());
        if n == 10 {
            requests.take(); // close(stream.Requests)
            continue;
        }
        n += 1;
        requests.as_ref().unwrap().send(n.to_string().into_bytes()).await.unwrap();
    }
    assert_eq!(n, 10);
    eventually("muxes released", Duration::from_secs(2), || conn.outgoing.Size() == 0 && conn.inStream.Size() == 0).await;

    // handler error: the stream ends with the RemoteErr
    let mut stream = conn.NewStream(Context::Background(), handlerTest2, b"Hello Grid World!").await.unwrap();
    stream.Requests.as_ref().unwrap().send(b" 1".to_vec()).await.unwrap();
    let mut res = stream.responses.recv().await.unwrap();
    let err = res.Err.take().expect("error response");
    assert_eq!(IsRemoteErr(&err), Some(RemoteErr("Hello Grid World! 1".to_string())), "{}", err);
    assert!(stream.responses.recv().await.is_none());
    eventually("muxes released", Duration::from_secs(2), || conn.outgoing.Size() == 0 && conn.inStream.Size() == 0).await;
    assert_no_active(&grid.Managers[1].Connection(&grid.Hosts[0]).unwrap());
    grid.Cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stream_cancel_reaches_the_server() {
    let grid = SetupTestGrid(2).await.unwrap();
    let (local, remote) = (grid.Managers[0].clone(), grid.Managers[1].clone());
    let (tx, mut rx) = mpsc::unbounded_channel::<()>();
    let h: StreamHandlerFn = Arc::new(move |ctx: Context, _p: Vec<u8>, _req: Option<mpsc::Receiver<Vec<u8>>>, _resp: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> {
        let tx = tx.clone();
        Box::pin(async move {
            ctx.cancelled().await;
            let _ = tx.send(());
            None
        })
    });
    for m in [&local, &remote] {
        m.RegisterStreamingHandler(handlerTest, StreamHandler { Handle: h.clone(), Subroute: String::new(), OutCapacity: 1, InCapacity: 1 }).unwrap();
    }
    let conn = local.Connection(&grid.Hosts[1]).unwrap();
    conn.WaitForConnect(Context::Background()).await.unwrap();

    let (ctx, cancel) = Context::Background().WithCancel();
    let mut stream = conn.NewStream(ctx, handlerTest, b"x").await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    cancel();
    tokio::time::timeout(Duration::from_secs(5), rx.recv()).await.expect("server handler context was not canceled").unwrap();
    let r = stream.responses.recv().await;
    match r {
        Some(resp) => assert!(resp.Err.is_some()),
        None => {}
    }
    eventually("muxes released", Duration::from_secs(3), || conn.outgoing.Size() == 0 && grid.Managers[1].Connection(&grid.Hosts[0]).unwrap().inStream.Size() == 0).await;
    grid.Cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stream_deadline_is_enforced() {
    let grid = SetupTestGrid(2).await.unwrap();
    let (local, remote) = (grid.Managers[0].clone(), grid.Managers[1].clone());
    let h: StreamHandlerFn = Arc::new(|ctx: Context, _p: Vec<u8>, _req: Option<mpsc::Receiver<Vec<u8>>>, _resp: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> {
        Box::pin(async move {
            ctx.cancelled().await;
            None
        })
    });
    for m in [&local, &remote] {
        m.RegisterStreamingHandler(handlerTest, StreamHandler { Handle: h.clone(), Subroute: String::new(), OutCapacity: 1, InCapacity: 1 }).unwrap();
    }
    let conn = local.Connection(&grid.Hosts[1]).unwrap();
    conn.WaitForConnect(Context::Background()).await.unwrap();
    let (ctx, _c) = Context::Background().WithTimeout(Duration::from_millis(500));
    let start = tokio::time::Instant::now();
    let mut stream = conn.NewStream(ctx, handlerTest, b"x").await.unwrap();
    let mut errs = 0;
    while let Some(r) = stream.responses.recv().await {
        if r.Err.is_some() {
            errs += 1;
        }
    }
    assert!(start.elapsed() < Duration::from_secs(4), "deadline not enforced: {:?}", start.elapsed());
    assert!(errs <= 1);
    eventually("muxes released", Duration::from_secs(3), || conn.outgoing.Size() == 0).await;
    grid.Cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn disconnect_cancels_calls_and_reconnects() {
    let grid = SetupTestGrid(2).await.unwrap();
    let (local, remote) = (grid.Managers[0].clone(), grid.Managers[1].clone());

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
        Arc::new(move |ctx: Context, _p: Vec<u8>, _req: Option<mpsc::Receiver<Vec<u8>>>, _resp: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> {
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
        m.RegisterSingleHandler(handlerTest, blocker.clone(), &[]).unwrap();
        m.RegisterStreamingHandler(handlerTest2, StreamHandler { Handle: stream_h.clone(), Subroute: String::new(), OutCapacity: 1, InCapacity: 1 }).unwrap();
    }
    let _ = release;
    let conn = local.Connection(&grid.Hosts[1]).unwrap();
    conn.WaitForConnect(Context::Background()).await.unwrap();
    let reconnects_before = conn.reconnects.load(Ordering::SeqCst);

    // a call in flight when the websocket dies must fail with the disconnect error, not hang
    let c2 = conn.clone();
    let call = tokio::spawn(async move { c2.Request(Context::Background(), handlerTest, b"Hello Grid World!").await });
    assert_eq!(got_rx.recv().await.unwrap(), "single");
    remote.debugMsg(debugKillInbound, &[]);
    local.debugMsg(debugKillInbound, &[]);
    let res = tokio::time::timeout(Duration::from_secs(10), call).await.expect("call did not return after disconnect").unwrap();
    assert!(res.is_err(), "request must fail when the connection is lost");

    // must reconnect by itself, and work again
    conn.WaitForConnect(Context::Background()).await.unwrap();
    grid.Managers[1].Connection(&grid.Hosts[0]).unwrap().WaitForConnect(Context::Background()).await.unwrap();

    let mut stream = conn.NewStream(Context::Background(), handlerTest2, b"x").await.unwrap();
    assert_eq!(got_rx.recv().await.unwrap(), "stream-start");
    remote.debugMsg(debugKillOutbound, &[]);
    local.debugMsg(debugKillOutbound, &[]);
    conn.WaitForConnect(Context::Background()).await.unwrap();
    // the server side of the stream gets its context canceled, the client sees an error or end of stream
    assert_eq!(tokio::time::timeout(Duration::from_secs(10), got_rx.recv()).await.unwrap().unwrap(), "stream-canceled");
    tokio::time::timeout(Duration::from_secs(10), async { while stream.responses.recv().await.is_some() {} }).await.unwrap();
    assert!(conn.reconnects.load(Ordering::SeqCst) >= reconnects_before);

    let m = register_echo_after_reconnect(&local, &remote).await;
    assert_eq!(m, b"after reconnect");
    grid.Cleanup();
}

async fn register_echo_after_reconnect(local: &Arc<Manager>, remote: &Arc<Manager>) -> Vec<u8> {
    // handlerTest2 is a stream on these managers; use a spare single handler id that was never registered
    let id = HandlerID(handlerTest.0 - 2);
    remote.RegisterSingleHandler(id, echo(), &[]).unwrap();
    let host = remote.HostName();
    let conn = local.Connection(&host).unwrap();
    conn.WaitForConnect(Context::Background()).await.unwrap();
    conn.Request(Context::Background(), id, b"after reconnect").await.unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn connection_ping_keeps_the_pong_fresh() {
    let grid = SetupTestGrid(2).await.unwrap();
    let (local, remote) = (grid.Managers[0].clone(), grid.Managers[1].clone());
    let conn = local.Connection(&grid.Hosts[1]).unwrap();
    conn.WaitForConnect(Context::Background()).await.unwrap();
    // connection level ping every second (the minimum the test hook accepts); each ping is answered by a pong that
    // refreshes LastPong. The hook only applies to connections made after it is set, so force a reconnect.
    local.debugMsg(debugSetConnPingDuration, &[DebugArg::Duration(Duration::from_secs(1))]);
    remote.debugMsg(debugSetConnPingDuration, &[DebugArg::Duration(Duration::from_secs(1))]);
    remote.debugMsg(debugKillInbound, &[]);
    local.debugMsg(debugKillInbound, &[]);
    tokio::time::sleep(Duration::from_millis(200)).await;
    conn.WaitForConnect(Context::Background()).await.unwrap();
    let first = conn.LastPong.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(3200)).await;
    let later = conn.LastPong.load(Ordering::SeqCst);
    assert!(later > first, "LastPong not advancing: {} -> {}", first, later);
    assert_eq!(conn.State(), StateConnected);
    let stats = conn.Stats();
    assert_eq!(stats.Connected, 1);
    assert!(stats.LastPingMS >= 0.0);
    grid.Cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stream_ping_keeps_an_idle_stream_alive() {
    let grid = SetupTestGrid(2).await.unwrap();
    let (local, remote) = (grid.Managers[0].clone(), grid.Managers[1].clone());
    // idle server handler: answers after 1.5s while the client pings every 100ms (testServerStreamPingRunning)
    let h: StreamHandlerFn = Arc::new(|_ctx: Context, _p: Vec<u8>, _req: Option<mpsc::Receiver<Vec<u8>>>, resp: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> {
        Box::pin(async move {
            tokio::time::sleep(Duration::from_millis(1500)).await;
            let _ = resp.send(b"done".to_vec()).await;
            None
        })
    });
    for m in [&local, &remote] {
        // the caller needs the handler's capacities too (Connection::NewStream looks the handler up locally)
        m.RegisterStreamingHandler(handlerTest, StreamHandler { Handle: h.clone(), Subroute: String::new(), OutCapacity: 1, InCapacity: 0 }).unwrap();
    }
    let conn = local.Connection(&grid.Hosts[1]).unwrap();
    conn.WaitForConnect(Context::Background()).await.unwrap();
    conn.debugMsg(debugSetClientPingDuration, &[DebugArg::Duration(Duration::from_millis(100))]);
    let mut stream = conn.NewStream(Context::Background(), handlerTest, b"x").await.unwrap();
    let r = tokio::time::timeout(Duration::from_secs(10), stream.responses.recv()).await.unwrap().unwrap();
    assert_eq!(r.Msg.as_deref(), Some(&b"done"[..]), "{:?}", r.Err.map(|e| e.to_string()));
    conn.debugMsg(debugSetClientPingDuration, &[DebugArg::Duration(clientPingInterval)]);
    grid.Cleanup();
}

// ---------------------------------------------------------------------------
// authentication and handshake failures against a real server
// ---------------------------------------------------------------------------

async fn raw_http(addr: &str, request: &str) -> String {
    let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
    s.write_all(request.as_bytes()).await.unwrap();
    let mut buf = vec![0u8; 4096];
    let n = tokio::time::timeout(Duration::from_secs(3), s.read(&mut buf)).await.unwrap().unwrap();
    String::from_utf8_lossy(&buf[..n]).to_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn server_rejects_bad_handshakes() {
    let grid = SetupTestGrid(2).await.unwrap();
    let addr = grid.Hosts[0].trim_start_matches("http://").to_string();
    // plain GET without Upgrade headers
    let r = raw_http(&addr, "GET /minio/grid/v1 HTTP/1.1\r\nHost: x\r\n\r\n").await;
    assert!(r.starts_with("HTTP/1.1 400"), "{}", r);
    // POST
    let r = raw_http(&addr, "POST /minio/grid/v1 HTTP/1.1\r\nHost: x\r\nContent-Length: 0\r\n\r\n").await;
    assert!(r.starts_with("HTTP/1.1 405"), "{}", r);
    // wrong websocket version: 426 with the version we speak
    let r = raw_http(&addr, "GET /minio/grid/v1 HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 8\r\n\r\n").await;
    assert!(r.starts_with("HTTP/1.1 426"), "{}", r);
    assert!(r.to_ascii_lowercase().contains("sec-websocket-version: 13"), "{}", r);
    // unknown route
    let r = raw_http(&addr, "GET /minio/grid/v2 HTTP/1.1\r\nHost: x\r\n\r\n").await;
    assert!(r.starts_with("HTTP/1.1 404"), "{}", r);
    grid.Cleanup();
}

// Two managers where the server side validates tokens: a client with the wrong token is refused during connect.
async fn manager_pair(token_ok: bool) -> (Arc<Manager>, Arc<Manager>, Vec<HttpTestServer>, Vec<String>) {
    let (hosts, listeners) = getHosts(2).unwrap();
    let dialer = NetDialer { Timeout: Duration::from_secs(1) };
    let (ready_tx, ready_rx) = tokio::sync::watch::channel(true);
    std::mem::forget(ready_tx);
    let mut managers = vec![];
    let mut servers = vec![];
    for (i, l) in listeners.into_iter().enumerate() {
        let auth: AuthFn = if i == 0 || token_ok { Arc::new(dummyNewToken) } else { Arc::new(|| "wrong".to_string()) };
        let m = NewManager(
            Context::Background(),
            ManagerOptions {
                Dialer: Some(ConnectWS(Some(dialer.DialContext()), auth.clone(), None)),
                Local: hosts[i].clone(),
                Hosts: hosts.clone(),
                AuthFn: Some(auth),
                AuthToken: Some(Arc::new(dummyTokenValidate)),
                BlockConnect: Some(ready_rx.clone()),
                RoutePath: RoutePath.to_string(),
                ..Default::default()
            },
        )
        .unwrap();
        let r = MuxRouter::new();
        r.Handle(RoutePath, m.Handler(Arc::new(dummyRequestValidate)));
        servers.push(startHTTPServer(l, &r));
        managers.push(m);
    }
    (managers[0].clone(), managers[1].clone(), servers, hosts)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wrong_token_never_connects() {
    let (a, b, servers, hosts) = manager_pair(false).await;
    // whichever side dials, the pair involves one node with a wrong token: that node's connection is refused either
    // as client (server says 'auth token') or the other side as client is accepted only when tokens validate.
    let ca = a.Connection(&hosts[1]).unwrap();
    let cb = b.Connection(&hosts[0]).unwrap();
    let (ctx, _c) = Context::Background().WithTimeout(Duration::from_millis(2500));
    let r = ca.WaitForConnect(ctx.clone()).await;
    let r2 = cb.WaitForConnect(ctx).await;
    // The initiator of the pair is one of the two; with a bad token on node 1, a connection can only come up if
    // node 0 initiates and node 1 (server) accepts node 0's good token. Both outcomes are legal, but a bad-token
    // dialer must not become Connected.
    let bad_dials = cb.State() == StateConnected && cb.side.ClientSide();
    assert!(!bad_dials, "a node with a wrong token connected as client");
    let _ = (r, r2);
    a.debugMsg(debugShutdown, &[]);
    b.debugMsg(debugShutdown, &[]);
    for s in servers {
        s.Close();
    }
}

// ---------------------------------------------------------------------------
// a hand written websocket client against a Rust manager: frames derived from the Go sources
// ---------------------------------------------------------------------------

fn hx(s: &str) -> Vec<u8> {
    let s: String = s.split_whitespace().collect();
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap()).collect()
}

// connection.go shouldConnect for (local, remote)
fn should_connect(local: &str, remote: &str) -> bool {
    let h0 = xxhash_rust::xxh3::xxh3_64(format!("{}{}", local, remote).as_bytes());
    let h1 = xxhash_rust::xxh3::xxh3_64(format!("{}{}", remote, local).as_bytes());
    if h0 == h1 {
        return local < remote;
    }
    h0 < h1
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hand_written_client_connects_requests_and_pings() {
    let (hosts, mut listeners) = getHosts(1).unwrap();
    let server_host = hosts[0].clone();
    // a peer name for which the server side must not initiate (the peer dials us)
    let peer = (0..1000).map(|i| format!("http://peer-{}:9000", i)).find(|p| !should_connect(&server_host, p)).unwrap();
    let all = vec![server_host.clone(), peer.clone()];
    let (_tx, rx) = tokio::sync::watch::channel(true);
    let m = NewManager(
        Context::Background(),
        ManagerOptions {
            Dialer: Some(ConnectWS(None, Arc::new(dummyNewToken), None)),
            Local: server_host.clone(),
            Hosts: all,
            AuthFn: Some(Arc::new(dummyNewToken)),
            AuthToken: Some(Arc::new(dummyTokenValidate)),
            BlockConnect: Some(rx),
            RoutePath: RoutePath.to_string(),
            ..Default::default()
        },
    )
    .unwrap();
    m.RegisterSingleHandler(handlerTest, echo(), &[]).unwrap();
    let router = MuxRouter::new();
    router.Handle(RoutePath, m.Handler(Arc::new(dummyRequestValidate)));
    let server = startHTTPServer(listeners.remove(0), &router);

    // opening handshake, byte for byte as gobwas writes it
    let addr = server_host.trim_start_matches("http://").to_string();
    let mut s = tokio::net::TcpStream::connect(&addr).await.unwrap();
    let key = "dGhlIHNhbXBsZSBub25jZQ==";
    let req = format!(
        "GET /minio/grid/v1 HTTP/1.1\r\nHost: {}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {}\r\nSec-WebSocket-Version: 13\r\nAuthorization: Bearer debug\r\nX-Minio-Time: 1\r\n\r\n",
        addr, key
    );
    s.write_all(req.as_bytes()).await.unwrap();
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
    let req = connectReq { ID: [7u8; 16], Host: peer.clone(), Time: t, Token: "debug".to_string() };
    let payload = req.MarshalMsg(Vec::new()).unwrap();
    let frame = message { Op: OpConnect, Payload: Some(payload), ..Default::default() }.MarshalMsg(Vec::new()).unwrap();
    wsutil::WriteMessage(&mut s, ws::StateClientSide, ws::OpBinary, frame).await.unwrap();

    // connectResp comes back as OpConnectResponse, unmasked, Accepted with the manager's own id
    let (data, op) = wsutil::ReadData(&mut s, ws::StateClientSide).await.unwrap();
    assert_eq!(op, ws::OpBinary);
    let mut msg = message::default();
    msg.parse(&data).unwrap();
    assert_eq!(msg.Op, OpConnectResponse);
    let mut resp = connectResp::default();
    resp.UnmarshalMsg(msg.Payload.as_deref().unwrap()).unwrap();
    assert!(resp.Accepted, "{}", resp.RejectedReason);
    assert_eq!(resp.ID, *m.ID.as_bytes());

    // connection level ping (mux 0): the pong echoes pingMsg.T
    let pt = std::time::SystemTime::now();
    let ping = pingMsg { T: pt }.MarshalMsg(Vec::new()).unwrap();
    let frame = message { Op: OpPing, DeadlineMS: 10000, Payload: Some(ping), ..Default::default() }.MarshalMsg(Vec::new()).unwrap();
    wsutil::WriteMessage(&mut s, ws::StateClientSide, ws::OpBinary, frame).await.unwrap();
    let pong = next_message(&mut s, |m| m.Op == OpPong).await;
    let mut pm = pongMsg::default();
    pm.UnmarshalMsg(pong.Payload.as_deref().unwrap()).unwrap();
    assert_eq!(pong.MuxID, 0);
    assert!(!pm.NotFound);
    assert_eq!(pm.T, pt);

    // single request on mux 1 to the echo handler: OpRequest -> OpResponse with the same mux id and FlagEOF
    let rq = message { Op: OpRequest, MuxID: 1, Seq: 0, Handler: handlerTest, Flags: FlagEOF, DeadlineMS: 5000, Payload: Some(b"derived".to_vec()), ..Default::default() };
    wsutil::WriteMessage(&mut s, ws::StateClientSide, ws::OpBinary, rq.MarshalMsg(Vec::new()).unwrap()).await.unwrap();
    let rs = next_message(&mut s, |m| m.Op == OpResponse).await;
    assert_eq!(rs.MuxID, 1);
    assert!(rs.Flags & FlagEOF != Flags(0));
    assert_eq!(rs.Payload.as_deref(), Some(&b"derived"[..]));

    // unknown handler on mux 2: OpMuxConnectError with the message
    let rq = message { Op: OpRequest, MuxID: 2, Handler: HandlerID(handlerTest.0 - 1), Flags: FlagEOF, Payload: Some(vec![]), ..Default::default() };
    wsutil::WriteMessage(&mut s, ws::StateClientSide, ws::OpBinary, rq.MarshalMsg(Vec::new()).unwrap()).await.unwrap();
    let er = next_message(&mut s, |m| m.Op == OpMuxConnectError).await;
    assert_eq!(er.MuxID, 2);
    let mut ce = muxConnectError::default();
    ce.UnmarshalMsg(er.Payload.as_deref().unwrap()).unwrap();
    assert!(ce.Error.contains("Invalid Handler"), "{}", ce.Error);

    // the manager side reports the connection as up
    let c = m.Connection(&peer).unwrap();
    assert_eq!(c.State(), StateConnected);
    assert!(!c.side.ClientSide());
    drop(s);
    m.debugMsg(debugShutdown, &[]);
    server.Close();
}

// reads frames until one matches (the server may send pings of its own in between)
async fn next_message(s: &mut tokio::net::TcpStream, pred: impl Fn(&message) -> bool) -> message {
    loop {
        let (data, _op) = tokio::time::timeout(Duration::from_secs(5), wsutil::ReadData(s, ws::StateClientSide)).await.expect("no frame within 5s").unwrap();
        let mut dec = message::default();
        let (_sub, mut rest) = dec.parse(&data).unwrap();
        if dec.Op == OpMerged {
            // merged: Seq messages as msgp bins
            let mut found = None;
            for _ in 0..dec.Seq {
                let (one, r) = s3lite::vendor::msgp::ReadBytesZC(rest).unwrap();
                rest = r;
                let mut inner = message::default();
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
    let (hosts, mut listeners) = getHosts(1).unwrap();
    let server_host = hosts[0].clone();
    let peer = (0..1000).map(|i| format!("http://peer-{}:9000", i)).find(|p| !should_connect(&server_host, p)).unwrap();
    let (_tx, rx) = tokio::sync::watch::channel(true);
    let m = NewManager(
        Context::Background(),
        ManagerOptions {
            Dialer: Some(ConnectWS(None, Arc::new(dummyNewToken), None)),
            Local: server_host.clone(),
            Hosts: vec![server_host.clone(), peer.clone()],
            AuthFn: Some(Arc::new(dummyNewToken)),
            AuthToken: Some(Arc::new(dummyTokenValidate)),
            BlockConnect: Some(rx),
            RoutePath: RoutePath.to_string(),
            ..Default::default()
        },
    )
    .unwrap();
    let router = MuxRouter::new();
    router.Handle(RoutePath, m.Handler(Arc::new(dummyRequestValidate)));
    let server = startHTTPServer(listeners.remove(0), &router);
    let addr = server_host.trim_start_matches("http://").to_string();

    // helper: handshake, send a connect with the given host/token/time, return the connectResp
    async fn try_connect(addr: &str, host: &str, token: &str, time: std::time::SystemTime) -> connectResp {
        let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
        let wsreq = format!(
            "GET /minio/grid/v1 HTTP/1.1\r\nHost: {}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\nAuthorization: Bearer debug\r\nX-Minio-Time: 1\r\n\r\n",
            addr
        );
        s.write_all(wsreq.as_bytes()).await.unwrap();
        let mut head = vec![];
        let mut one = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            s.read_exact(&mut one).await.unwrap();
            head.push(one[0]);
        }
        let req = connectReq { ID: [9u8; 16], Host: host.to_string(), Time: time, Token: token.to_string() };
        let frame = message { Op: OpConnect, Payload: Some(req.MarshalMsg(Vec::new()).unwrap()), ..Default::default() }.MarshalMsg(Vec::new()).unwrap();
        wsutil::WriteMessage(&mut s, ws::StateClientSide, ws::OpBinary, frame).await.unwrap();
        let (data, _) = wsutil::ReadData(&mut s, ws::StateClientSide).await.unwrap();
        let mut msg = message::default();
        msg.parse(&data).unwrap();
        assert_eq!(msg.Op, OpConnectResponse);
        let mut resp = connectResp::default();
        resp.UnmarshalMsg(msg.Payload.as_deref().unwrap()).unwrap();
        resp
    }

    let now = std::time::SystemTime::now();
    // unknown host (manager.go: "unknown incoming host: %v")
    let r = try_connect(&addr, "http://nobody:9000", "debug", now).await;
    assert!(!r.Accepted);
    assert!(r.RejectedReason.contains("unknown incoming host"), "{}", r.RejectedReason);
    // bad token ("auth token: ...")
    let r = try_connect(&addr, &peer, "nope", now).await;
    assert!(!r.Accepted);
    assert!(r.RejectedReason.contains("auth token"), "{}", r.RejectedReason);
    // clock skew above 5 minutes ("time difference too large between servers")
    let r = try_connect(&addr, &peer, "debug", now - Duration::from_secs(600)).await;
    assert!(!r.Accepted);
    assert!(r.RejectedReason.contains("time difference too large"), "{}", r.RejectedReason);
    m.debugMsg(debugShutdown, &[]);
    server.Close();
}

// ---------------------------------------------------------------------------
// bootstrap verification (cmd/bootstrap-peer-server.go): identical binaries match, mixed ones are refused
// ---------------------------------------------------------------------------

#[test]
fn bootstrap_diff_accepts_identical_and_rejects_mixed_binaries() {
    use s3lite::cmd::ServerSystemConfig;
    let a = ServerSystemConfig { NEndpoints: 4, CmdLines: vec!["http://node{1...2}/data{1...2}".to_string()], SrvEnv: Default::default(), Checksum: "d41d8cd98f00b204e9800998ecf8427e".to_string() };
    assert!(a.Diff(&a.clone()).is_ok());

    // another binary (another MD5): the message names both checksums
    let mut other = a.clone();
    other.Checksum = "0cc175b9c0f1b6a831c399e269772661".to_string();
    assert_eq!(a.Diff(&other).unwrap_err().to_string(), "Expected s3.lite binary checksum: d41d8cd98f00b204e9800998ecf8427e, seen: 0cc175b9c0f1b6a831c399e269772661");

    // other differences keep their own messages
    let mut other = a.clone();
    other.NEndpoints = 6;
    assert_eq!(a.Diff(&other).unwrap_err().to_string(), "Expected number of endpoints 4, seen 6");
    let mut other = a.clone();
    other.CmdLines = vec!["http://node{1...3}/data{1...2}".to_string()];
    assert!(a.Diff(&other).unwrap_err().to_string().starts_with("Expected command line argument"));
    let mut other = a.clone();
    other.SrvEnv.insert("MINIO_STORAGE_CLASS_STANDARD".to_string(), "x".to_string());
    assert!(a.Diff(&other).unwrap_err().to_string().contains("Extra environment values"));
}