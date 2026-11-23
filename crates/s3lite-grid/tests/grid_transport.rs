//! Rust grid server and client in one process, over real TCP and the real websocket upgrade (internal/grid).
//!
//! Ports the shape of go-src/internal/grid/grid_test.go and connection_test.go: single requests, streams, errors,
//! mux ids, ping, disconnect and reconnect. `SetupTestGrid` starts one HTTP server per manager (hyper) and the
//! managers dial each other through `ConnectWS`, so every byte goes through the websocket handshake and framing code
//! that a Go peer would talk to. The last tests drive a manager with a hand written websocket client (frames built
//! from the Go sources, see grid_wire.rs) instead of a second Rust manager.
use futures::future::BoxFuture;
use s3lite_grid::internal::grid::{
    AuthFn, CLIENT_PING_INTERVAL, ConnectReq, ConnectResp, Connection, DEBUG_KILL_INBOUND,
    DEBUG_KILL_OUTBOUND, DEBUG_SET_CLIENT_PING_DURATION, DEBUG_SET_CONN_PING_DURATION,
    DEBUG_SHUTDOWN, DebugArg, FLAG_EOF, Flags, HandlerID, HttpTestServer, Manager, ManagerOptions,
    Message, MuxConnectError, MuxRouter, NetDialer, OP_CONNECT, OP_CONNECT_RESPONSE, OP_MERGED,
    OP_MUX_CONNECT_ERROR, OP_PING, OP_PONG, OP_REQUEST, OP_RESPONSE, PingMsg, PongMsg, ROUTE_PATH,
    Receiver, STATE_CONNECTED, Sender, TestGrid, connect_ws, connection, dummy_new_token,
    dummy_request_validate, dummy_token_validate, get_hosts, grid, manager, msg, new_manager,
    setup_test_grid, start_http_server, stream, ws, wsutil,
};
use s3lite_grid::internal::grid::handlers::{
    HANDLER_TEST, HANDLER_TEST2, RemoteErr, Requester, RoundTripper, SingleHandlerFn,
    StreamHandler, StreamHandlerFn, Streamer, is_remote_err,
};
use base64::Engine as _;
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

fn register_single(manager: &Manager) {
    manager.register_single_handler(HANDLER_TEST, echo(), &[]).unwrap();
    manager.register_single_handler(HANDLER_TEST2, fail(), &[]).unwrap();
}

async fn send_numbered_responses(payload: Vec<u8>, response: mpsc::Sender<Vec<u8>>) -> Option<RemoteErr> {
    for n in 0..=10 {
        let mut test_payload = payload.clone();
        test_payload.extend_from_slice(n.to_string().as_bytes());
        if response.send(test_payload).await.is_err() {
            break;
        }
    }
    None
}

// handlerTest: answers with the initial payload followed by 0..=10. handlerTest2: fails at once with the payload.
fn register_streams(manager: &Manager) {
    let stream_handler_fn: StreamHandlerFn = Arc::new(|_ctx: Ctx, payload: Vec<u8>, response: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> {
        Box::pin(send_numbered_responses(payload, response))
    });
    manager.register_streaming_handler(HANDLER_TEST, StreamHandler { handle: stream_handler_fn, subroute: String::new(), out_capacity: 1 }).unwrap();
    let h2: StreamHandlerFn = Arc::new(|_ctx: Ctx, payload: Vec<u8>, _resp: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> {
        Box::pin(async move { Some(RemoteErr(String::from_utf8_lossy(&payload).to_string())) })
    });
    manager.register_streaming_handler(HANDLER_TEST2, StreamHandler { handle: h2, subroute: String::new(), out_capacity: 1 }).unwrap();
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

fn assert_no_active(connection: &Connection) {
    assert_eq!(connection.outgoing.size(), 0, "{}: outgoing muxes left", connection.string());
    assert_eq!(connection.in_stream.size(), 0, "{}: incoming muxes left", connection.string());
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

// 64 concurrent requests on one websocket: all answered, each with its own mux id; returns how many succeeded
async fn run_concurrent_requests(conn: &Arc<Connection>) -> usize {
    let n = Arc::new(AtomicUsize::new(0));
    let mut tasks = vec![];
    for i in 0..64 {
        let conn = conn.clone();
        let n = n.clone();
        tasks.push(tokio::spawn(async move {
            let payload = format!("concurrent {i}");
            let request = conn.request(Ctx::background(), HANDLER_TEST, payload.as_bytes()).await.unwrap();
            assert_eq!(request, payload.as_bytes());
            n.fetch_add(1, Ordering::SeqCst);
        }));
    }
    for task in tasks {
        task.await.unwrap();
    }
    n.load(Ordering::SeqCst)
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

    assert_eq!(run_concurrent_requests(&conn).await, 64);
    assert_eq!(conn.next_id.load(Ordering::SeqCst), start + 10 + 64);
    eventually("muxes released", Duration::from_secs(2), || conn.outgoing.size() == 0).await;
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

    // eleven responses on one mux, then the end of the stream
    let mut stream = conn.new_stream(Ctx::background(), HANDLER_TEST, b"Hello Grid World!").await.unwrap();
    let mut got = vec![];
    stream.results(|bytes| { got.push(bytes); Ok(()) }).await.unwrap();
    let want: Vec<Vec<u8>> = (0..=10).map(|n| format!("Hello Grid World!{n}").into_bytes()).collect();
    assert_eq!(got, want);
    eventually("muxes released", Duration::from_secs(2), || conn.outgoing.size() == 0 && conn.in_stream.size() == 0).await;

    // handler error: the stream ends with the RemoteErr
    let mut stream = conn.new_stream(Ctx::background(), HANDLER_TEST2, b"Hello Grid World! 1").await.unwrap();
    let error = stream.results(|_| Ok(())).await.unwrap_err();
    assert_eq!(is_remote_err(&error), Some(RemoteErr("Hello Grid World! 1".to_string())), "{error}");
    eventually("muxes released", Duration::from_secs(2), || conn.outgoing.size() == 0 && conn.in_stream.size() == 0).await;
    assert_no_active(&grid.managers[1].connection(&grid.hosts[0]).unwrap());
    grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stream_cancel_reaches_the_server() {
    let grid = setup_test_grid(2).await.unwrap();
    let (local, remote) = (grid.managers[0].clone(), grid.managers[1].clone());
    let (sender, mut receiver) = mpsc::unbounded_channel::<()>();
    let stream_handler_fn: StreamHandlerFn = Arc::new(move |ctx: Ctx, _p: Vec<u8>, _resp: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> {
        let sender = sender.clone();
        Box::pin(async move {
            ctx.cancelled().await;
            let _ = sender.send(());
            None
        })
    });
    for item in [&local, &remote] {
        item.register_streaming_handler(HANDLER_TEST, StreamHandler { handle: stream_handler_fn.clone(), subroute: String::new(), out_capacity: 1 }).unwrap();
    }
    let conn = local.connection(&grid.hosts[1]).unwrap();
    conn.wait_for_connect(Ctx::background()).await.unwrap();

    let ctx = Ctx::background().child();
    let mut stream = conn.new_stream(ctx.clone(), HANDLER_TEST, b"x").await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    ctx.cancel();
    tokio::time::timeout(Duration::from_secs(5), receiver.recv()).await.expect("server handler context was not canceled").unwrap();
    let recv = stream.responses.recv().await;
    if let Some(response) = recv { assert!(response.err.is_some()) }
    eventually("muxes released", Duration::from_secs(3), || conn.outgoing.size() == 0 && grid.managers[1].connection(&grid.hosts[0]).unwrap().in_stream.size() == 0).await;
    grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stream_deadline_is_enforced() {
    let grid = setup_test_grid(2).await.unwrap();
    let (local, remote) = (grid.managers[0].clone(), grid.managers[1].clone());
    let stream_handler_fn: StreamHandlerFn = Arc::new(|ctx: Ctx, _p: Vec<u8>, _resp: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> {
        Box::pin(async move {
            ctx.cancelled().await;
            None
        })
    });
    for item in [&local, &remote] {
        item.register_streaming_handler(HANDLER_TEST, StreamHandler { handle: stream_handler_fn.clone(), subroute: String::new(), out_capacity: 1 }).unwrap();
    }
    let conn = local.connection(&grid.hosts[1]).unwrap();
    conn.wait_for_connect(Ctx::background()).await.unwrap();
    let ctx = Ctx::background().with_timeout(Duration::from_millis(500));
    let start = tokio::time::Instant::now();
    let mut stream = conn.new_stream(ctx, HANDLER_TEST, b"x").await.unwrap();
    let mut errs = 0;
    while let Some(recv) = stream.responses.recv().await {
        if recv.err.is_some() {
            errs += 1;
        }
    }
    assert!(start.elapsed() < Duration::from_secs(4), "deadline not enforced: {:?}", start.elapsed());
    assert!(errs <= 1);
    eventually("muxes released", Duration::from_secs(3), || conn.outgoing.size() == 0).await;
    grid.cleanup();
}

// handlerTest blocks until released
fn blocking_single_handler(got_tx: mpsc::UnboundedSender<&'static str>) -> SingleHandlerFn {
    Arc::new(move |_p: Vec<u8>| {
        let _ = got_tx.send("single");
        // runs on a runtime thread: poll until the test is over
        std::thread::sleep(Duration::from_millis(1500));
        (None, None)
    })
}

async fn signal_stream_lifetime(ctx: Ctx, got_tx: mpsc::UnboundedSender<&'static str>) -> Option<RemoteErr> {
    let _ = got_tx.send("stream-start");
    ctx.cancelled().await;
    let _ = got_tx.send("stream-canceled");
    None
}

// handlerTest2 (stream) blocks until its context ends
fn signalling_stream_handler(got_tx: mpsc::UnboundedSender<&'static str>) -> StreamHandlerFn {
    Arc::new(move |ctx: Ctx, _p: Vec<u8>, _resp: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> {
        Box::pin(signal_stream_lifetime(ctx, got_tx.clone()))
    })
}

// Two managers with the blocking single handler and the signalling stream handler, and a connected client side.
struct DisconnectFixture {
    local: Arc<Manager>,
    remote: Arc<Manager>,
    conn: Arc<Connection>,
    got_rx: mpsc::UnboundedReceiver<&'static str>,
    _got_tx: mpsc::UnboundedSender<&'static str>,
}

impl DisconnectFixture {
    async fn start(grid: &TestGrid) -> Self {
        let (local, remote) = (grid.managers[0].clone(), grid.managers[1].clone());
        let (got_tx, got_rx) = mpsc::unbounded_channel::<&'static str>();
        let blocker = blocking_single_handler(got_tx.clone());
        let stream_h = signalling_stream_handler(got_tx.clone());
        for message in [&local, &remote] {
            message.register_single_handler(HANDLER_TEST, blocker.clone(), &[]).unwrap();
            message.register_streaming_handler(HANDLER_TEST2, StreamHandler { handle: stream_h.clone(), subroute: String::new(), out_capacity: 1 }).unwrap();
        }
        let conn = local.connection(&grid.hosts[1]).unwrap();
        conn.wait_for_connect(Ctx::background()).await.unwrap();
        Self { local, remote, conn, got_rx, _got_tx: got_tx }
    }

    // a call in flight when the websocket dies must fail with the disconnect error, not hang
    async fn assert_call_fails_on_disconnect(&mut self) {
        let c2 = self.conn.clone();
        let call = tokio::spawn(async move { c2.request(Ctx::background(), HANDLER_TEST, b"Hello Grid World!").await });
        assert_eq!(self.got_rx.recv().await.unwrap(), "single");
        self.remote.debug_msg(DEBUG_KILL_INBOUND, &[]);
        self.local.debug_msg(DEBUG_KILL_INBOUND, &[]);
        let res = tokio::time::timeout(Duration::from_secs(10), call).await.expect("call did not return after disconnect").unwrap();
        assert!(res.is_err(), "request must fail when the connection is lost");
    }

    // must reconnect by itself, and work again
    async fn wait_reconnected(&self, grid: &TestGrid) {
        self.conn.wait_for_connect(Ctx::background()).await.unwrap();
        grid.managers[1].connection(&grid.hosts[0]).unwrap().wait_for_connect(Ctx::background()).await.unwrap();
    }

    async fn assert_stream_canceled_on_kill(&mut self) {
        let mut stream = self.conn.new_stream(Ctx::background(), HANDLER_TEST2, b"x").await.unwrap();
        assert_eq!(self.got_rx.recv().await.unwrap(), "stream-start");
        self.remote.debug_msg(DEBUG_KILL_OUTBOUND, &[]);
        self.local.debug_msg(DEBUG_KILL_OUTBOUND, &[]);
        self.conn.wait_for_connect(Ctx::background()).await.unwrap();
        // the server side of the stream gets its context canceled, the client sees an error or end of stream
        assert_eq!(tokio::time::timeout(Duration::from_secs(10), self.got_rx.recv()).await.unwrap().unwrap(), "stream-canceled");
        tokio::time::timeout(Duration::from_secs(10), async { while stream.responses.recv().await.is_some() {} }).await.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn disconnect_cancels_calls_and_reconnects() {
    let grid = setup_test_grid(2).await.unwrap();
    let mut fixture = DisconnectFixture::start(&grid).await;
    let reconnects_before = fixture.conn.reconnects.load(Ordering::SeqCst);

    fixture.assert_call_fails_on_disconnect().await;
    fixture.wait_reconnected(&grid).await;
    fixture.assert_stream_canceled_on_kill().await;
    assert!(fixture.conn.reconnects.load(Ordering::SeqCst) >= reconnects_before);

    let message = register_echo_after_reconnect(&fixture.local, &fixture.remote).await;
    assert_eq!(message, b"after reconnect");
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
    let stream_handler_fn: StreamHandlerFn = Arc::new(|_ctx: Ctx, _p: Vec<u8>, response: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> {
        Box::pin(async move {
            tokio::time::sleep(Duration::from_millis(1500)).await;
            let _ = response.send(b"done".to_vec()).await;
            None
        })
    });
    for item in [&local, &remote] {
        // the caller needs the handler's capacities too (Connection::NewStream looks the handler up locally)
        item.register_streaming_handler(HANDLER_TEST, StreamHandler { handle: stream_handler_fn.clone(), subroute: String::new(), out_capacity: 1 }).unwrap();
    }
    let conn = local.connection(&grid.hosts[1]).unwrap();
    conn.wait_for_connect(Ctx::background()).await.unwrap();
    conn.debug_msg(DEBUG_SET_CLIENT_PING_DURATION, &[DebugArg::Duration(Duration::from_millis(100))]);
    let mut stream = conn.new_stream(Ctx::background(), HANDLER_TEST, b"x").await.unwrap();
    let test_timeout = tokio::time::timeout(Duration::from_secs(10), stream.responses.recv()).await.unwrap().unwrap();
    assert_eq!(test_timeout.msg.as_deref(), Some(&b"done"[..]), "{:?}", test_timeout.err.map(|entry| entry.to_string()));
    conn.debug_msg(DEBUG_SET_CLIENT_PING_DURATION, &[DebugArg::Duration(CLIENT_PING_INTERVAL)]);
    grid.cleanup();
}

// ---------------------------------------------------------------------------
// authentication and handshake failures against a real server
// ---------------------------------------------------------------------------

async fn raw_http(address: &str, request: &str) -> String {
    let mut tcp_stream = tokio::net::TcpStream::connect(address).await.unwrap();
    tcp_stream.write_all(request.as_bytes()).await.unwrap();
    let mut buffer = vec![0u8; 4096];
    let n = tokio::time::timeout(Duration::from_secs(3), tcp_stream.read(&mut buffer)).await.unwrap().unwrap();
    String::from_utf8_lossy(&buffer[..n]).to_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn server_rejects_bad_handshakes() {
    let grid = setup_test_grid(2).await.unwrap();
    let address = grid.hosts[0].trim_start_matches("http://").to_string();
    // plain GET without Upgrade headers
    let test_raw_http = raw_http(&address, "GET /minio/grid/v1 HTTP/1.1\r\nHost: x\r\n\r\n").await;
    assert!(test_raw_http.starts_with("HTTP/1.1 400"), "{}", test_raw_http);
    // POST
    let test_raw_http = raw_http(&address, "POST /minio/grid/v1 HTTP/1.1\r\nHost: x\r\nContent-Length: 0\r\n\r\n").await;
    assert!(test_raw_http.starts_with("HTTP/1.1 405"), "{}", test_raw_http);
    // wrong websocket version: 426 with the version we speak
    let test_raw_http = raw_http(&address, "GET /minio/grid/v1 HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 8\r\n\r\n").await;
    assert!(test_raw_http.starts_with("HTTP/1.1 426"), "{}", test_raw_http);
    assert!(test_raw_http.to_ascii_lowercase().contains("sec-websocket-version: 13"), "{}", test_raw_http);
    // unknown route
    let test_raw_http = raw_http(&address, "GET /minio/grid/v2 HTTP/1.1\r\nHost: x\r\n\r\n").await;
    assert!(test_raw_http.starts_with("HTTP/1.1 404"), "{}", test_raw_http);
    grid.cleanup();
}

// Two managers where the server side validates tokens: a client with the wrong token is refused during connect.
async fn manager_pair(token_ok: bool) -> (Arc<Manager>, Arc<Manager>, Vec<HttpTestServer>, Vec<String>) {
    let (hosts, listeners) = get_hosts(2);
    let dialer = NetDialer;
    let (ready_tx, ready_rx) = tokio::sync::watch::channel(true);
    std::mem::forget(ready_tx);
    let mut managers = vec![];
    let mut servers = vec![];
    for (i, value) in listeners.into_iter().enumerate() {
        let auth: AuthFn = if i == 0 || token_ok { Arc::new(dummy_new_token) } else { Arc::new(|| "wrong".to_string()) };
        let manager = new_manager(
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
        let mux_router = MuxRouter::new();
        mux_router.handle(ROUTE_PATH, manager.handler(Arc::new(dummy_request_validate)));
        servers.push(start_http_server(value, &mux_router));
        managers.push(manager);
    }
    (managers[0].clone(), managers[1].clone(), servers, hosts)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wrong_token_never_connects() {
    let (manager, other_manager, servers, hosts) = manager_pair(false).await;
    // whichever side dials, the pair involves one node with a wrong token: that node's connection is refused either
    // as client (server says 'auth token') or the other side as client is accepted only when tokens validate.
    let ca = manager.connection(&hosts[1]).unwrap();
    let cb = other_manager.connection(&hosts[0]).unwrap();
    let ctx = Ctx::background().with_timeout(Duration::from_millis(2500));
    let wait_for_connect = ca.wait_for_connect(ctx.clone()).await;
    let r2 = cb.wait_for_connect(ctx).await;
    // The initiator of the pair is one of the two; with a bad token on node 1, a connection can only come up if
    // node 0 initiates and node 1 (server) accepts node 0's good token. Both outcomes are legal, but a bad-token
    // dialer must not become Connected.
    let bad_dials = cb.state() == STATE_CONNECTED && cb.side.client_side();
    assert!(!bad_dials, "a node with a wrong token connected as client");
    let _ = (wait_for_connect, r2);
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
    other_manager.debug_msg(DEBUG_SHUTDOWN, &[]);
    for server in servers {
        server.close();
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

// A manager that is the server side for a peer that dials it, behind a real HTTP server.
struct PeerFixture {
    address: String,
    peer: String,
    manager: Arc<Manager>,
    server: HttpTestServer,
    _ready: tokio::sync::watch::Sender<bool>,
}

impl PeerFixture {
    fn start() -> Self {
        let (hosts, mut listeners) = get_hosts(1);
        let server_host = hosts[0].clone();
        // a peer name for which the server side must not initiate (the peer dials us)
        let peer = (0..1000).map(|i| format!("http://peer-{i}:9000")).find(|item| !should_connect(&server_host, item)).unwrap();
        let (ready, receiver) = tokio::sync::watch::channel(true);
        let manager = peer_manager(&server_host, &peer, receiver);
        let router = MuxRouter::new();
        router.handle(ROUTE_PATH, manager.handler(Arc::new(dummy_request_validate)));
        let server = start_http_server(listeners.remove(0), &router);
        let address = server_host.trim_start_matches("http://").to_string();
        Self { address, peer, manager, server, _ready: ready }
    }

    fn shutdown(self) {
        self.manager.debug_msg(DEBUG_SHUTDOWN, &[]);
        self.server.close();
    }
}

fn peer_manager(server_host: &str, peer: &str, receiver: tokio::sync::watch::Receiver<bool>) -> Arc<Manager> {
    new_manager(
        Ctx::background(),
        ManagerOptions {
            dialer: Some(connect_ws(None, Arc::new(dummy_new_token), None)),
            local: server_host.to_string(),
            hosts: vec![server_host.to_string(), peer.to_string()],
            auth_fn: Some(Arc::new(dummy_new_token)),
            auth_token: Some(Arc::new(dummy_token_validate)),
            block_connect: Some(receiver),
            route_path: ROUTE_PATH.to_string(),
            ..Default::default()
        },
    )
    .unwrap()
}

// opening handshake, byte for byte as gobwas writes it; returns the stream and the raw response head
async fn websocket_handshake(address: &str) -> (tokio::net::TcpStream, Vec<u8>) {
    let mut tcp_stream = tokio::net::TcpStream::connect(address).await.unwrap();
    let key = "dGhlIHNhbXBsZSBub25jZQ==";
    let request = format!(
        "GET /minio/grid/v1 HTTP/1.1\r\nHost: {address}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\nAuthorization: Bearer debug\r\nX-Minio-Time: 1\r\n\r\n"
    );
    tcp_stream.write_all(request.as_bytes()).await.unwrap();
    let mut head = vec![];
    let mut one = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        tcp_stream.read_exact(&mut one).await.unwrap();
        head.push(one[0]);
    }
    (tcp_stream, head)
}

async fn send_frame(tcp_stream: &mut tokio::net::TcpStream, frame: Vec<u8>) {
    wsutil::write_message(tcp_stream, ws::STATE_CLIENT_SIDE, ws::OP_BINARY, frame).await.unwrap();
}

fn decode_connect_response(data: &[u8]) -> ConnectResp {
    let mut msg = Message::default();
    msg.parse(data).unwrap();
    assert_eq!(msg.op, OP_CONNECT_RESPONSE);
    let mut response = ConnectResp::default();
    response.unmarshal_msg(msg.payload.as_deref().unwrap()).unwrap();
    response
}

fn assert_upgrade_head(head: &str) {
    assert!(head.starts_with("HTTP/1.1 101"), "{}", head);
    let lower = head.to_ascii_lowercase();
    assert!(lower.contains("upgrade: websocket"), "{}", head);
    assert!(lower.contains("connection: upgrade"), "{}", head);
    assert!(head.contains("s3pPLMBiTxaQ9kYGzzhZRbK+xOo="), "{}", head);
}

// connect message: message{Op: OpConnect, Payload: connectReq} as one masked binary frame
async fn assert_connect_accepted(tcp_stream: &mut tokio::net::TcpStream, fixture: &PeerFixture) {
    let test_now = std::time::SystemTime::now();
    let request = ConnectReq { id: [7u8; 16], host: fixture.peer.clone(), time: test_now, token: "debug".to_string() };
    let payload = request.marshal_msg(Vec::new()).unwrap();
    let frame = Message { op: OP_CONNECT, payload: Some(payload), ..Default::default() }.marshal_msg(Vec::new()).unwrap();
    send_frame(tcp_stream, frame).await;

    // connectResp comes back as OpConnectResponse, unmasked, Accepted with the manager's own id
    let (data, op) = wsutil::read_data(tcp_stream, ws::STATE_CLIENT_SIDE).await.unwrap();
    assert_eq!(op, ws::OP_BINARY);
    let response = decode_connect_response(&data);
    assert!(response.accepted, "{}", response.rejected_reason);
    assert_eq!(response.id, *fixture.manager.id.as_bytes());
}

// connection level ping (mux 0): the pong echoes pingMsg.T
async fn assert_ping_pong(tcp_stream: &mut tokio::net::TcpStream) {
    let ping_time = std::time::SystemTime::now();
    let ping = PingMsg { time: ping_time }.marshal_msg(Vec::new()).unwrap();
    let frame = Message { op: OP_PING, deadline_ms: 10000, payload: Some(ping), ..Default::default() }.marshal_msg(Vec::new()).unwrap();
    send_frame(tcp_stream, frame).await;
    let pong = next_message(tcp_stream, |message| message.op == OP_PONG).await;
    let mut pong_msg = PongMsg::default();
    pong_msg.unmarshal_msg(pong.payload.as_deref().unwrap()).unwrap();
    assert_eq!(pong.mux_id, 0);
    assert!(!pong_msg.not_found);
    assert_eq!(pong_msg.time, ping_time);
}

// single request on mux 1 to the echo handler: OpRequest -> OpResponse with the same mux id and FlagEOF
async fn assert_echo_request(tcp_stream: &mut tokio::net::TcpStream) {
    let request = Message { op: OP_REQUEST, mux_id: 1, seq: 0, handler: HANDLER_TEST, flags: FLAG_EOF, deadline_ms: 5000, payload: Some(b"derived".to_vec()), ..Default::default() };
    send_frame(tcp_stream, request.marshal_msg(Vec::new()).unwrap()).await;
    let response = next_message(tcp_stream, |message| message.op == OP_RESPONSE).await;
    assert_eq!(response.mux_id, 1);
    assert!(response.flags & FLAG_EOF != Flags(0));
    assert_eq!(response.payload.as_deref(), Some(&b"derived"[..]));
}

// unknown handler on mux 2: OpMuxConnectError with the message
async fn assert_unknown_handler(tcp_stream: &mut tokio::net::TcpStream) {
    let request = Message { op: OP_REQUEST, mux_id: 2, handler: HandlerID(HANDLER_TEST.0 - 1), flags: FLAG_EOF, payload: Some(vec![]), ..Default::default() };
    send_frame(tcp_stream, request.marshal_msg(Vec::new()).unwrap()).await;
    let error_message = next_message(tcp_stream, |message| message.op == OP_MUX_CONNECT_ERROR).await;
    assert_eq!(error_message.mux_id, 2);
    let mut connect_error = MuxConnectError::default();
    connect_error.unmarshal_msg(error_message.payload.as_deref().unwrap()).unwrap();
    assert!(connect_error.error.contains("Invalid Handler"), "{}", connect_error.error);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hand_written_client_connects_requests_and_pings() {
    let fixture = PeerFixture::start();
    fixture.manager.register_single_handler(HANDLER_TEST, echo(), &[]).unwrap();
    let (mut tcp_stream, head) = websocket_handshake(&fixture.address).await;
    assert_upgrade_head(&String::from_utf8(head).unwrap());
    assert_connect_accepted(&mut tcp_stream, &fixture).await;
    assert_ping_pong(&mut tcp_stream).await;
    assert_echo_request(&mut tcp_stream).await;
    assert_unknown_handler(&mut tcp_stream).await;

    // the manager side reports the connection as up
    let connection = fixture.manager.connection(&fixture.peer).unwrap();
    assert_eq!(connection.state(), STATE_CONNECTED);
    assert!(!connection.side.client_side());
    drop(tcp_stream);
    fixture.shutdown();
}

// reads frames until one matches (the server may send pings of its own in between)
async fn next_message(tcp_stream: &mut tokio::net::TcpStream, pred: impl Fn(&Message) -> bool) -> Message {
    loop {
        let (data, _op) = tokio::time::timeout(Duration::from_secs(5), wsutil::read_data(tcp_stream, ws::STATE_CLIENT_SIDE)).await.expect("no frame within 5s").unwrap();
        let mut dec = Message::default();
        let (_sub, rest) = dec.parse(&data).unwrap();
        if dec.op == OP_MERGED {
            if let Some(found) = find_in_merged(&dec, rest, &pred) {
                return found;
            }
            continue;
        }
        if pred(&dec) {
            return dec;
        }
    }
}

// merged: Seq messages as msgp bins; the first one that matches
fn find_in_merged(dec: &Message, mut rest: &[u8], pred: &impl Fn(&Message) -> bool) -> Option<Message> {
    let mut found = None;
    for _ in 0..dec.seq {
        let (one, value) = s3lite_msgp::read_bytes_zc(rest).unwrap();
        rest = value;
        let mut inner = Message::default();
        inner.parse(one).unwrap();
        if found.is_none() && pred(&inner) {
            found = Some(inner);
        }
    }
    found
}

// handshake, send a connect with the given host/token/time, return the connectResp
async fn try_connect(address: &str, host: &str, token: &str, time: std::time::SystemTime) -> ConnectResp {
    let (mut tcp_stream, _head) = websocket_handshake(address).await;
    let request = ConnectReq { id: [9u8; 16], host: host.to_string(), time, token: token.to_string() };
    let frame = Message { op: OP_CONNECT, payload: Some(request.marshal_msg(Vec::new()).unwrap()), ..Default::default() }.marshal_msg(Vec::new()).unwrap();
    send_frame(&mut tcp_stream, frame).await;
    let (data, _) = wsutil::read_data(&mut tcp_stream, ws::STATE_CLIENT_SIDE).await.unwrap();
    decode_connect_response(&data)
}

async fn assert_rejected(address: &str, host: &str, token: &str, time: std::time::SystemTime, reason_part: &str) {
    let connect_resp = try_connect(address, host, token, time).await;
    assert!(!connect_resp.accepted);
    assert!(connect_resp.rejected_reason.contains(reason_part), "{}", connect_resp.rejected_reason);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn rejected_connect_carries_a_reason() {
    let fixture = PeerFixture::start();
    let now = std::time::SystemTime::now();
    // unknown host (manager.go: "unknown incoming host: %v")
    assert_rejected(&fixture.address, "http://nobody:9000", "debug", now, "unknown incoming host").await;
    // bad token ("auth token: ...")
    assert_rejected(&fixture.address, &fixture.peer, "nope", now, "auth token").await;
    // clock skew above 5 minutes ("time difference too large between servers")
    assert_rejected(&fixture.address, &fixture.peer, "debug", now - Duration::from_secs(600), "time difference too large").await;
    fixture.shutdown();
}
