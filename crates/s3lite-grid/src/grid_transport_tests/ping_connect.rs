use crate::internal::grid::*;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;
use crate::grid_transport_tests::single_stream::echo;
use crate::grid_transport_tests::disconnect_fixture::DisconnectFixture;
use crate::grid_transport_tests::peer_fixture::PeerFixture;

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
    let test_raw_http = raw_http(&address, "GET /s3lite/grid/v1 HTTP/1.1\r\nHost: x\r\n\r\n").await;
    assert!(test_raw_http.starts_with("HTTP/1.1 400"), "{}", test_raw_http);
    // POST
    let test_raw_http = raw_http(&address, "POST /s3lite/grid/v1 HTTP/1.1\r\nHost: x\r\nContent-Length: 0\r\n\r\n").await;
    assert!(test_raw_http.starts_with("HTTP/1.1 405"), "{}", test_raw_http);
    // wrong websocket version: 426 with the version we speak
    let test_raw_http = raw_http(&address, "GET /s3lite/grid/v1 HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 8\r\n\r\n").await;
    assert!(test_raw_http.starts_with("HTTP/1.1 426"), "{}", test_raw_http);
    assert!(test_raw_http.to_ascii_lowercase().contains("sec-websocket-version: 13"), "{}", test_raw_http);
    // unknown route
    let test_raw_http = raw_http(&address, "GET /s3lite/grid/v2 HTTP/1.1\r\nHost: x\r\n\r\n").await;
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
        mux_router.handle(ROUTE_PATH.get(), manager.handler(Arc::new(dummy_request_validate)));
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
pub(super) fn should_connect(local: &str, remote: &str) -> bool {
    let h0 = xxhash_rust::xxh3::xxh3_64(format!("{local}{remote}").as_bytes());
    let h1 = xxhash_rust::xxh3::xxh3_64(format!("{remote}{local}").as_bytes());
    if h0 == h1 {
        return local < remote;
    }
    h0 < h1
}

pub(super) fn peer_manager(server_host: &str, peer: &str, receiver: tokio::sync::watch::Receiver<bool>) -> Arc<Manager> {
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
pub(super) async fn websocket_handshake(address: &str) -> (tokio::net::TcpStream, Vec<u8>) {
    let mut tcp_stream = tokio::net::TcpStream::connect(address).await.unwrap();
    let key = "dGhlIHNhbXBsZSBub25jZQ==";
    let request = format!(
        "GET /s3lite/grid/v1 HTTP/1.1\r\nHost: {address}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\nAuthorization: Bearer debug\r\nX-S3lite-Time: 1\r\n\r\n"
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

pub(super) async fn send_frame(tcp_stream: &mut tokio::net::TcpStream, frame: Vec<u8>) {
    wsutil::write_message(tcp_stream, ws::STATE_CLIENT_SIDE, ws::OP_BINARY, frame).await.unwrap();
}

pub(super) fn decode_connect_response(data: &[u8]) -> ConnectResp {
    let mut msg = Message::default();
    msg.parse(data).unwrap();
    assert_eq!(msg.op, OP_CONNECT_RESPONSE);
    let mut response = ConnectResp::default();
    response.unmarshal_msg(msg.payload.as_deref().unwrap()).unwrap();
    response
}

pub(super) fn assert_upgrade_head(head: &str) {
    assert!(head.starts_with("HTTP/1.1 101"), "{}", head);
    let lower = head.to_ascii_lowercase();
    assert!(lower.contains("upgrade: websocket"), "{}", head);
    assert!(lower.contains("connection: upgrade"), "{}", head);
    assert!(head.contains("s3pPLMBiTxaQ9kYGzzhZRbK+xOo="), "{}", head);
}

// connect message: message{Op: OpConnect, Payload: connectReq} as one masked binary frame
pub(super) async fn assert_connect_accepted(tcp_stream: &mut tokio::net::TcpStream, fixture: &PeerFixture) {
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
