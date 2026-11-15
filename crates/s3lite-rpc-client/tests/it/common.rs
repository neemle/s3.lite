//! Shared doubles: a fake HTTP/1.1 peer (one request per connection, `Connection: close`), the installed environment.
#![allow(dead_code)]
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid::{
    dummyNewToken, dummyTokenValidate, ConnectWS, Manager, ManagerOptions, NetDialer, NewManager, RoutePath,
};
use s3lite_http::internal::http::{ConnSettings, RoundTripper};
use s3lite_rpc_client::cmd::{newStorageRESTClient, storageRESTClient};
use s3lite_rpc_client::{set_env, RpcClientEnv};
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
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        FakeServer::serve(l, Arc::new(responder))
    }

    /// Starts a peer on a port that was reserved earlier (the "node comes back" half of the offline / online tests).
    pub async fn start_on(addr: SocketAddr, responder: impl Fn(&Seen) -> Reply + Send + Sync + 'static) -> FakeServer {
        let l = TcpListener::bind(addr).await.unwrap();
        FakeServer::serve(l, Arc::new(responder))
    }

    fn serve(l: TcpListener, responder: Responder) -> FakeServer {
        let addr = l.local_addr().unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        let task = tokio::spawn(async move {
            loop {
                let (s, _) = match l.accept().await {
                    Ok(c) => c,
                    Err(_) => return,
                };
                let (log, responder) = (log.clone(), responder.clone());
                tokio::spawn(async move { handle(s, log, responder).await });
            }
        });
        FakeServer { addr, seen, task }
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
            .filter(|s| !s.path.ends_with("/health") && !s.path.contains("/grid/"))
            .collect()
    }
}

impl Drop for FakeServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// A port nobody listens on: bind, remember, drop.
pub fn dead_addr() -> SocketAddr {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap()
}

async fn handle(mut s: TcpStream, log: Arc<Mutex<Vec<Seen>>>, responder: Responder) {
    let seen = match read_request(&mut s).await {
        Some(r) => r,
        None => return,
    };
    let reply = responder(&seen);
    log.lock().unwrap().push(seen);
    let head = format!(
        "HTTP/1.1 {} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        reply.status,
        reply.body.len()
    );
    let _ = s.write_all(head.as_bytes()).await;
    let _ = s.write_all(&reply.body).await;
    let _ = s.shutdown().await;
}

/// Reads until `more(buf)` says the buffer is complete; false when the peer closed first.
async fn fill(s: &mut TcpStream, buf: &mut Vec<u8>, done: impl Fn(&[u8]) -> bool) -> bool {
    while !done(buf) {
        let mut chunk = [0u8; 4096];
        match s.read(&mut chunk).await {
            Ok(0) | Err(_) => return false,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
    true
}

fn head_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

async fn read_request(s: &mut TcpStream) -> Option<Seen> {
    let mut buf = Vec::new();
    if !fill(s, &mut buf, |b| head_end(b).is_some()).await {
        return None;
    }
    let end = head_end(&buf)?;
    let mut seen = parse_head(&String::from_utf8_lossy(&buf[..end]));
    let rest = buf[end + 4..].to_vec();
    seen.body = if seen
        .headers
        .get("transfer-encoding")
        .map_or(false, |v| v.contains("chunked"))
    {
        read_chunked(s, rest).await
    } else {
        let want: usize = seen
            .headers
            .get("content-length")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let mut body = rest;
        fill(s, &mut body, |b| b.len() >= want).await;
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
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    let headers = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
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
async fn read_chunked(s: &mut TcpStream, mut raw: Vec<u8>) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        if !fill(s, &mut raw, |b| b.windows(2).any(|w| w == b"\r\n")).await {
            return out;
        }
        let line_end = raw.windows(2).position(|w| w == b"\r\n").unwrap();
        let size = usize::from_str_radix(String::from_utf8_lossy(&raw[..line_end]).trim(), 16).unwrap_or(0);
        raw.drain(..line_end + 2);
        if size == 0 || !fill(s, &mut raw, |b| b.len() >= size + 2).await {
            return out;
        }
        out.extend_from_slice(&raw[..size]);
        raw.drain(..size + 2);
    }
}

/// The environment the tests install: the real HTTP transport, a fixed token, the managers a test hands in.
pub struct TestEnv {
    transport: Arc<dyn RoundTripper>,
    pub grid: Mutex<Option<Arc<Manager>>>,
    pub lock_grid: Mutex<Option<Arc<Manager>>>,
}

impl RpcClientEnv for TestEnv {
    fn internode_transport(&self) -> Option<Arc<dyn RoundTripper>> {
        Some(self.transport.clone())
    }

    fn cached_auth_token(&self) -> Box<dyn Fn() -> String + Send + Sync> {
        Box::new(|| {
            if crate::panics::PANIC_IN_TOKEN.with(|p| p.get()) {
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

/// Installs (once per test binary) and returns the test environment.
pub fn env() -> &'static TestEnv {
    static ENV: OnceLock<&'static TestEnv> = OnceLock::new();
    ENV.get_or_init(|| {
        let transport: Arc<dyn RoundTripper> = Arc::new(ConnSettings::default().getDefaultTransport(4));
        let e: &'static TestEnv = Box::leak(Box::new(TestEnv {
            transport,
            grid: Mutex::new(None),
            lock_grid: Mutex::new(None),
        }));
        assert!(
            set_env(e),
            "no other environment may be installed before the tests' one"
        );
        e
    })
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
    let dialer = NetDialer {
        Timeout: Duration::from_secs(1),
    };
    let (never, blocked) = tokio::sync::watch::channel(false);
    Box::leak(Box::new(never)); // the sender must outlive the manager, or the block is lifted
    let opts = ManagerOptions {
        Dialer: Some(ConnectWS(Some(dialer.DialContext()), Arc::new(dummyNewToken), None)),
        Local: local.clone(),
        Hosts: vec![local, remote.to_string()],
        AuthFn: Some(Arc::new(dummyNewToken)),
        AuthToken: Some(Arc::new(dummyTokenValidate)),
        BlockConnect: Some(blocked),
        RoutePath: RoutePath.to_string(),
        ..Default::default()
    };
    NewManager(Ctx::background().child(), opts).unwrap()
}

/// A storage client whose REST side talks to `srv` (the grid side is not connected).
pub async fn storage_client(srv: &FakeServer, disk: &str, health_check: bool) -> storageRESTClient {
    storage_client_at(&srv.host(), disk, health_check).await
}

pub async fn storage_client_at(host: &str, disk: &str, health_check: bool) -> storageRESTClient {
    env();
    let remote = format!("http://{host}");
    let ep = s3lite_types::cmd::NewEndpoint(&format!("{remote}{disk}")).unwrap();
    newStorageRESTClient(ep, health_check, &manager_for(&remote)).unwrap()
}
