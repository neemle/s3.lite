use crate::internal::{grid, http, rest};
use crate::RpcClientHost;
use parking_lot::Mutex;
use s3lite_ctx::Ctx;
use s3lite_types::cmd::endpoint::Endpoint;
use std::collections::HashMap;
use std::io::Cursor;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::sync::watch;

pub(crate) const LOCAL: &str = "http://rpc-local.example:9000";
pub(crate) const PEER: &str = "http://rpc-peer.example:9000";
pub(crate) const PEER_HOST: &str = "rpc-peer.example:9000";
pub(crate) const DRIVE: &str = "/archive-drive";

/// Supplies the grid's upgrade with an in-memory stream and uses registered replies as the peer double.
pub(crate) struct GridPair {
    pub(crate) ctx: Ctx,
    pub(crate) client: Arc<grid::Manager>,
    pub(crate) peer: Arc<grid::Manager>,
    upgrades: Upgrades,
    allow_connections: watch::Sender<bool>,
}

type Upgrades = Arc<Mutex<HashMap<&'static str, grid::HttpHandlerFunc>>>;

impl GridPair {
    pub(crate) async fn connected() -> Self {
        let pair = Self::waiting();
        pair.allow_connections.send(true).unwrap();
        pair.client.connection(PEER).unwrap().wait_for_connect(pair.ctx.with_timeout(Duration::from_secs(3))).await.unwrap();
        pair
    }

    pub(crate) fn waiting() -> Self {
        let ctx = Ctx::background().child();
        let hubs = Upgrades::default();
        let (allow_connections, waiting) = watch::channel(false);
        let client = manager(&ctx, LOCAL, PEER, hubs.clone(), waiting.clone());
        let peer = manager(&ctx, PEER, LOCAL, hubs.clone(), waiting);
        hubs.lock().extend([
            (LOCAL, client.handler(Arc::new(|_| Ok(())))),
            (PEER, peer.handler(Arc::new(|_| Ok(())))),
        ]);
        Self { ctx, client, peer, upgrades: hubs, allow_connections }
    }
}

impl Drop for GridPair {
    fn drop(&mut self) {
        self.ctx.cancel();
        self.upgrades.lock().clear();
    }
}

fn manager(ctx: &Ctx, local: &str, remote: &'static str, hubs: Upgrades, waiting: watch::Receiver<bool>) -> Arc<grid::Manager> {
    let options = grid::ManagerOptions {
        local: local.into(),
        hosts: vec![LOCAL.into(), PEER.into()],
        route_path: grid::ROUTE_PATH.get().into(),
        block_connect: Some(waiting),
        dialer: Some(Arc::new(move |ctx, _url| {
            let accept = hubs.lock().get(remote).cloned();
            Box::pin(async move {
                let accept = accept.ok_or_else(|| anyhow::anyhow!("the test peer has stopped"))?;
                Ok(memory_connection(ctx, accept))
            })
        })),
        auth_fn: Some(Arc::new(|| "unit-peer-token".into())),
        auth_token: Some(Arc::new(|token| {
            anyhow::ensure!(token == "unit-peer-token", "unexpected fixture peer token");
            Ok(())
        })),
        single_request_timeout: Some(Duration::from_secs(3)),
        ..Default::default()
    };
    grid::new_manager(ctx.clone(), options).unwrap()
}

fn memory_connection(ctx: Ctx, handle: grid::HttpHandlerFunc) -> grid::NetConn {
    let (dial, accept) = tokio::io::duplex(64 * 1024);
    let upgrade: grid::UpgradeFn = Box::new(move |_| Box::pin(async move { Ok(Box::new(accept) as grid::NetConn) }));
    let headers = [
        ("Connection", "Upgrade"),
        ("Upgrade", "websocket"),
        ("Sec-Websocket-Version", "13"),
        ("Sec-Websocket-Key", "dGhlIHNhbXBsZSBub25jZQ=="),
    ];
    let request = grid::HttpRequest {
        method: "GET".into(), url: grid::ROUTE_PATH.get().into(), remote_addr: "192.0.2.1:9000".into(),
        header: headers.into_iter().map(|(name, value)| (name.into(), value.into())).collect(),
        ctx, proto_major: 1, proto_minor: 1, host: PEER_HOST.into(), upgrade: Mutex::new(Some(upgrade)),
    };
    tokio::spawn(async move {
        let response = handle(request).await;
        assert_eq!(response.status, 101);
    });
    Box::new(dial)
}

pub(crate) fn endpoint() -> Endpoint {
    Endpoint {
        url: s3lite_urlkit::URL { scheme: "http".into(), host: PEER_HOST.into(), path: DRIVE.into(), ..Default::default() },
        pool_idx: 1,
        set_idx: 2,
        disk_idx: 3,
        ..Default::default()
    }
}

pub(crate) struct TestHost {
    pub(crate) grid: Arc<grid::Manager>,
    pub(crate) transport: Option<Arc<dyn http::RoundTripper>>,
}

impl RpcClientHost for TestHost {
    fn grid(&self) -> Option<Arc<grid::Manager>> {
        Some(self.grid.clone())
    }
    fn lock_grid(&self) -> Option<Arc<grid::Manager>> {
        self.grid()
    }
    fn internode_transport(&self) -> Option<Arc<dyn http::RoundTripper>> {
        self.transport.clone()
    }
    fn cached_auth_token(&self) -> Box<dyn Fn() -> String + Send + Sync> {
        Box::new(|| "fixture-rest-token".into())
    }
    fn drive_max_timeout(&self) -> Duration {
        Duration::from_secs(3)
    }
    fn is_dist_erasure(&self) -> bool {
        true
    }
}

pub(crate) fn ok<T>(response: T) -> (T, Option<grid::RemoteErr>) {
    (response, None)
}

pub(crate) struct RestFixture<F>(pub(crate) F);

#[async_trait::async_trait]
impl<F> rest::RoundTripper for RestFixture<F>
where
    F: Fn(rest::HttpRequest) -> anyhow::Result<rest::HttpResponse> + Send + Sync,
{
    async fn round_trip(&self, request: rest::HttpRequest) -> anyhow::Result<rest::HttpResponse> {
        (self.0)(request)
    }
}

pub(crate) fn response(status_code: u16, payload: impl Into<Vec<u8>>) -> rest::HttpResponse {
    rest::HttpResponse {
        status: status_code.to_string(), status_code, header: Default::default(),
        body: Box::new(rest::NopCloser(Cursor::new(payload.into()))),
    }
}

pub(crate) fn health_transport(expected_path: &'static str, status: u16, body: &'static str) -> Arc<dyn http::RoundTripper> {
    let mut transport = http::Transport::default();
    transport.dial_context = Some(Arc::new(move |_, _, address| Box::pin(async move {
        assert_eq!(address, PEER_HOST);
        let (client, peer) = tokio::io::duplex(2048);
        tokio::spawn(answer_health(peer, expected_path, status, body));
        Ok(Box::new(client) as _)
    })));
    Arc::new(transport)
}

async fn answer_health(mut stream: DuplexStream, path: &str, status: u16, body: &str) {
    let mut header = Vec::new();
    while !header.ends_with(b"\r\n\r\n") {
        header.push(stream.read_u8().await.unwrap());
    }
    let header = String::from_utf8(header).unwrap();
    assert!(header.starts_with(&format!("POST {path} HTTP/1.1\r\n")), "{header}");
    assert!(header.to_ascii_lowercase().contains("authorization: bearer fixture-rest-token\r\n"), "{header}");
    let reply = format!("HTTP/1.1 {status} Health\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    stream.write_all(reply.as_bytes()).await.unwrap();
    // Let the client consume the response before the test peer closes its side.
    let _ = stream.read_u8().await;
}
