//! Shared doubles: a fake HTTP/1.1 peer (one request per connection, `Connection: close`), the test host.
#![allow(dead_code)]
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid::{
    dummy_new_token, dummy_token_validate, connect_ws, Manager, ManagerOptions, NetDialer, new_manager, ROUTE_PATH,
};
use s3lite_http::internal::http::{ConnSettings, RoundTripper};
use s3lite_rpc_client::cmd::{new_storage_rest_client, StorageRESTClient};
use s3lite_rpc_client::RpcClientHost;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// The bearer token the test environment hands to the clients.
pub const TOKEN: &str = "test-node-token";

/// One request as the fake peer saw it.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    pub method: String,
    pub path: String,
    pub query: HashMap<String, String>,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

/// The answer of the fake peer.
pub struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn ok(body: &[u8]) -> Reply {
        Reply {
            status: 200,
            body: body.to_vec(),
        }
    }

    pub fn status(status: u16, body: &str) -> Reply {
        Reply {
            status,
            body: body.as_bytes().to_vec(),
        }
    }
}

type Responder = Arc<dyn Fn(&Seen) -> Reply + Send + Sync>;

/// A fake peer listening on 127.0.0.1:<ephemeral>; `seen()` is the request log.
pub struct FakeServer {
    pub addr: SocketAddr,
    seen: Arc<Mutex<Vec<Seen>>>,
    task: tokio::task::JoinHandle<()>,
}

impl FakeServer {
    pub async fn start(responder: impl Fn(&Seen) -> Reply + Send + Sync + 'static) -> FakeServer {
        let tcp_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        FakeServer::serve(tcp_listener, Arc::new(responder))
    }

    /// Starts a peer on a port that was reserved earlier (the "node comes back" half of the offline / online tests).
    pub async fn start_on(address: SocketAddr, responder: impl Fn(&Seen) -> Reply + Send + Sync + 'static) -> FakeServer {
        let tcp_listener = TcpListener::bind(address).await.unwrap();
        FakeServer::serve(tcp_listener, Arc::new(responder))
    }

    fn serve(tcp_listener: TcpListener, responder: Responder) -> FakeServer {
        let address = tcp_listener.local_addr().unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        let task = tokio::spawn(accept_loop(tcp_listener, log, responder));
        FakeServer { addr: address, seen, task }
    }

    pub fn host(&self) -> String {
        self.addr.to_string()
    }

    pub fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }

    /// The requests that are not health probes (nor grid upgrades).
    pub fn calls(&self) -> Vec<Seen> {
        self.seen()
            .into_iter()
            .filter(|request| !request.path.ends_with("/health") && !request.path.contains("/grid/"))
            .collect()
    }
}

impl Drop for FakeServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn accept_loop(tcp_listener: TcpListener, log: Arc<Mutex<Vec<Seen>>>, responder: Responder) {
    loop {
        let Ok((stream, _)) = tcp_listener.accept().await else { return };
        let (log, responder) = (log.clone(), responder.clone());
        tokio::spawn(async move { handle(stream, log, responder).await });
    }
}

/// A port nobody listens on: bind, remember, drop.
pub fn dead_addr() -> SocketAddr {
    let tcp_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    tcp_listener.local_addr().unwrap()
}

async fn handle(mut tcp_stream: TcpStream, log: Arc<Mutex<Vec<Seen>>>, responder: Responder) {
    let Some(seen) = read_request(&mut tcp_stream).await else { return };
    let reply = responder(&seen);
    log.lock().unwrap().push(seen);
    let head = format!(
        "HTTP/1.1 {} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        reply.status,
        reply.body.len()
    );
    let _ = tcp_stream.write_all(head.as_bytes()).await;
    let _ = tcp_stream.write_all(&reply.body).await;
    let _ = tcp_stream.shutdown().await;
}

/// Reads until `more(buf)` says the buffer is complete; false when the peer closed first.
async fn fill(tcp_stream: &mut TcpStream, buffer: &mut Vec<u8>, done: impl Fn(&[u8]) -> bool) -> bool {
    while !done(buffer) {
        let mut chunk = [0u8; 4096];
        match tcp_stream.read(&mut chunk).await {
            Ok(0) | Err(_) => return false,
            Ok(n) => buffer.extend_from_slice(&chunk[..n]),
        }
    }
    true
}

fn head_end(buffer: &[u8]) -> Option<usize> {
    buffer.windows(4).position(|w| w == b"\r\n\r\n")
}

async fn read_request(tcp_stream: &mut TcpStream) -> Option<Seen> {
    let mut buffer = Vec::new();
    if !fill(tcp_stream, &mut buffer, |head| head_end(head).is_some()).await {
        return None;
    }
    let end = head_end(&buffer)?;
    let mut seen = parse_head(&String::from_utf8_lossy(&buffer[..end]));
    let rest = buffer[end + 4..].to_vec();
    seen.body = if seen
        .headers
        .get("transfer-encoding")
        .is_some_and(|transfer_encoding| transfer_encoding.contains("chunked"))
    {
        read_chunked(tcp_stream, rest).await
    } else {
        let want: usize = seen
            .headers
            .get("content-length")
            .and_then(|transfer_encoding| transfer_encoding.parse().ok())
            .unwrap_or(0);
        let mut body = rest;
        fill(tcp_stream, &mut body, |head| head.len() >= want).await;
        body
    };
    Some(seen)
}

fn parse_head(head: &str) -> Seen {
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or("").split(' ');
    let method = first.next().unwrap_or("").to_string();
    let target = first.next().unwrap_or("");
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let query = url::form_urlencoded::parse(query.as_bytes())
        .map(|(k, header_value)| (k.to_string(), header_value.to_string()))
        .collect();
    let headers = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(k, header_value)| (k.trim().to_ascii_lowercase(), header_value.trim().to_string()))
        .collect();
    Seen {
        method,
        path: path.to_string(),
        query,
        headers,
        body: Vec::new(),
    }
}

/// Decodes a chunked request body (the clients stream bodies of unknown length).
async fn read_chunked(tcp_stream: &mut TcpStream, mut raw: Vec<u8>) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        if !fill(tcp_stream, &mut raw, |bytes| bytes.windows(2).any(|w| w == b"\r\n")).await {
            return out;
        }
        let line_end = raw.windows(2).position(|w| w == b"\r\n").unwrap();
        let size = usize::from_str_radix(String::from_utf8_lossy(&raw[..line_end]).trim(), 16).unwrap_or(0);
        raw.drain(..line_end + 2);
        if size == 0 || !fill(tcp_stream, &mut raw, |bytes| bytes.len() >= size + 2).await {
            return out;
        }
        out.extend_from_slice(&raw[..size]);
        raw.drain(..size + 2);
    }
}

/// The host the tests hand to the clients: the real HTTP transport, a fixed token, the managers a test hands in.
pub struct TestEnv {
    transport: Arc<dyn RoundTripper>,
    pub grid: Mutex<Option<Arc<Manager>>>,
    pub lock_grid: Mutex<Option<Arc<Manager>>>,
}

impl RpcClientHost for TestEnv {
    fn internode_transport(&self) -> Option<Arc<dyn RoundTripper>> {
        Some(self.transport.clone())
    }

    fn cached_auth_token(&self) -> Box<dyn Fn() -> String + Send + Sync> {
        Box::new(|| {
            if crate::panics::PANIC_IN_TOKEN.with(std::cell::Cell::get) {
                panic!("token function panicked");
            }
            TOKEN.to_string()
        })
    }

    fn drive_max_timeout(&self) -> Duration {
        Duration::from_secs(5)
    }

    fn grid(&self) -> Option<Arc<Manager>> {
        self.grid.lock().unwrap().clone()
    }

    fn lock_grid(&self) -> Option<Arc<Manager>> {
        self.lock_grid.lock().unwrap().clone()
    }
}

/// The test host of this test binary (created on first use; the grid managers a test registers are shared by all).
pub fn env() -> &'static Arc<TestEnv> {
    static ENV: OnceLock<Arc<TestEnv>> = OnceLock::new();
    ENV.get_or_init(|| {
        let transport: Arc<dyn RoundTripper> = Arc::new(ConnSettings::default().get_default_transport(4));
        Arc::new(TestEnv {
            transport,
            grid: Mutex::new(None),
            lock_grid: Mutex::new(None),
        })
    })
}

/// The test host as the clients take it.
pub fn rpc_host() -> Arc<dyn RpcClientHost> {
    env().clone()
}

/// Polls `f` every 20 ms until it holds or `secs` seconds passed.
pub async fn eventually(what: &str, secs: u64, mut f: impl FnMut() -> bool) {
    let start = tokio::time::Instant::now();
    while !f() {
        assert!(
            start.elapsed() < Duration::from_secs(secs),
            "timed out waiting for: {what}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// A grid manager that knows `remote` as its only peer but is blocked from connecting: the REST tests need the
/// connection object of the endpoint's grid host, not a websocket.
pub fn manager_for(remote: &str) -> Arc<Manager> {
    let local = "http://127.0.0.1:1".to_string();
    let dialer = NetDialer;
    let (never, blocked) = tokio::sync::watch::channel(false);
    Box::leak(Box::new(never)); // the sender must outlive the manager, or the block is lifted
    let options = ManagerOptions {
        dialer: Some(connect_ws(Some(dialer.dial_context()), Arc::new(dummy_new_token), None)),
        local: local.clone(),
        hosts: vec![local, remote.to_string()],
        auth_fn: Some(Arc::new(dummy_new_token)),
        auth_token: Some(Arc::new(dummy_token_validate)),
        block_connect: Some(blocked),
        route_path: ROUTE_PATH.to_string(),
        ..Default::default()
    };
    new_manager(Ctx::background().child(), options).unwrap()
}

/// A storage client whose REST side talks to `srv` (the grid side is not connected).
pub async fn storage_client(server: &FakeServer, disk: &str, health_check: bool) -> StorageRESTClient {
    storage_client_at(&server.host(), disk, health_check).await
}

pub async fn storage_client_at(host: &str, disk: &str, health_check: bool) -> StorageRESTClient {
    env();
    let remote = format!("http://{host}");
    let endpoint = s3lite_types::cmd::new_endpoint(&format!("{remote}{disk}")).unwrap();
    new_storage_rest_client(endpoint, health_check, &manager_for(&remote), rpc_host()).unwrap()
}
