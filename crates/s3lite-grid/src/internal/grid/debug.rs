//! PORT OF go-src/internal/grid/debug.go (181 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;

// Copyright (c) 2015-2023 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.

//go:generate stringer -type=debugMsg $GOFILE

// debugMsg is a debug message for testing purposes.
// may only be used for tests.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
pub struct debugMsg(pub i32);

pub const debugPrint: bool = false;
pub const debugReqs: bool = false;

pub const debugShutdown: debugMsg = debugMsg(0);
pub const debugKillInbound: debugMsg = debugMsg(1);
pub const debugKillOutbound: debugMsg = debugMsg(2);
pub const debugWaitForExit: debugMsg = debugMsg(3);
pub const debugSetConnPingDuration: debugMsg = debugMsg(4);
pub const debugSetClientPingDuration: debugMsg = debugMsg(5);
pub const debugAddToDeadline: debugMsg = debugMsg(6);
pub const debugIsOutgoingClosed: debugMsg = debugMsg(7);
pub const debugBlockInboundMessages: debugMsg = debugMsg(8);

// TestGrid contains a grid of servers for testing purposes.
// TODO(port): httptest.Server / net.Listener / mux.Router
pub struct TestGrid {
    pub Servers: Vec<HttpTestServer>,
    pub Listeners: Vec<std::net::TcpListener>,
    pub Managers: Vec<Arc<Manager>>,
    pub Mux: Vec<MuxRouter>,
    pub Hosts: Vec<String>,
    pub cleanupOnce: std::sync::Once,
    pub cancel: Ctx,
}

// httptest.Server: a plain HTTP/1.1 listener dispatching to the MuxRouter by path.
pub struct HttpTestServer {
    pub handle: Option<tokio::task::JoinHandle<()>>,
}
impl HttpTestServer {
    pub fn Close(&self) {
        if let Some(h) = &self.handle {
            h.abort();
        }
    }
}

// mux Router: exact-path routes only (all the test grid needs).
#[derive(Clone, Default)]
pub struct MuxRouter {
    routes: Arc<parking_lot::Mutex<HashMap<String, HttpHandlerFunc>>>,
}
impl MuxRouter {
    pub fn new() -> MuxRouter {
        MuxRouter::default()
    }
    pub fn Handle(&self, path: &str, handler: HttpHandlerFunc) {
        self.routes.lock().insert(path.to_string(), handler);
    }
}

// SetupTestGrid creates a new grid for testing purposes.
// Select the number of hosts to create.
// Call (TestGrid).Cleanup() when done.
pub async fn SetupTestGrid(n: usize) -> Result<TestGrid> {
    SetupTestGridWithRequestTimeout(n, None).await
}

// SetupTestGridWithRequestTimeout is SetupTestGrid with the deadline of a single request that carries none
// (ManagerOptions::SingleRequestTimeout) set on every manager.
pub async fn SetupTestGridWithRequestTimeout(n: usize, singleRequestTimeout: Option<Duration>) -> Result<TestGrid> {
    let (hosts, mut listeners) = getHosts(n)?;
    // dialer := &net.Dialer{ Timeout: 5 * time.Second }
    let dialer = NetDialer { Timeout: Duration::from_secs(5) };
    let ready = tokio::sync::watch::channel(false);
    let ctx = Ctx::background();
    let ctx = ctx.child(); let cancel = ctx.clone();
    let mut res = TestGrid {
        Servers: vec![],
        Listeners: vec![],
        Managers: vec![],
        Mux: vec![],
        Hosts: hosts.clone(),
        cleanupOnce: std::sync::Once::new(),
        cancel,
    };
    let listeners2: Vec<std::net::TcpListener> = listeners.drain(..).collect();
    for (i, listener) in listeners2.into_iter().enumerate() {
        let options = testManagerOptions(hosts[i].clone(), &hosts, &dialer, &ready.1, singleRequestTimeout);
        res.addServer(NewManager(ctx.clone(), options)?, listener)?;
    }
    let _ = ready.0.send(true); // close(ready)
    for m in &res.Managers {
        for remote in m.Targets() {
            m.Connection(&remote).unwrap().WaitForConnect(ctx.clone()).await?;
        }
    }
    Ok(res)
}

// The options of the manager of test host `host`; connections stay blocked until `ready` turns true.
fn testManagerOptions(
    host: String,
    hosts: &[String],
    dialer: &NetDialer,
    ready: &tokio::sync::watch::Receiver<bool>,
    singleRequestTimeout: Option<Duration>,
) -> ManagerOptions {
    ManagerOptions {
        Dialer: Some(ConnectWS(Some(dialer.DialContext()), Arc::new(dummyNewToken), None)),
        Local: host,
        Hosts: hosts.to_vec(),
        AuthFn: Some(Arc::new(dummyNewToken)),
        AuthToken: Some(Arc::new(dummyTokenValidate)),
        BlockConnect: Some(ready.clone()),
        RoutePath: RoutePath.to_string(),
        SingleRequestTimeout: singleRequestTimeout,
        ..Default::default()
    }
}

impl TestGrid {
    // Cleanup will clean up the test grid.
    pub fn Cleanup(&self) {
        self.cancel.cancel();
        self.cleanupOnce.call_once(|| {
            for manager in &self.Managers {
                manager.debugMsg(debugShutdown, &[]);
            }
            for server in &self.Servers {
                server.Close();
            }
            for listener in &self.Listeners {
                drop(listener); // listener.Close()
            }
        });
    }

    // addServer serves the manager on the listener.
    fn addServer(&mut self, manager: Arc<Manager>, listener: std::net::TcpListener) -> Result<()> {
        let m = MuxRouter::new();
        m.Handle(RoutePath, manager.Handler(Arc::new(dummyRequestValidate)));
        self.Managers.push(manager);
        let l2 = listener.try_clone()?;
        self.Servers.push(startHTTPServer(listener, &m));
        self.Listeners.push(l2);
        self.Mux.push(m);
        Ok(())
    }

    // WaitAllConnect will wait for all connections to be established.
    pub async fn WaitAllConnect(&self, ctx: Ctx) {
        for manager in &self.Managers {
            waitConnectedToPeers(manager, &ctx).await;
        }
    }
}

// Waits until `manager` is connected to all of its remote hosts.
async fn waitConnectedToPeers(manager: &Manager, ctx: &Ctx) {
    for remote in manager.Targets() {
        if manager.HostName() == remote {
            continue;
        }
        if let Err(err) = manager.Connection(&remote).unwrap().WaitForConnect(ctx.clone()).await {
            panic!("{}", err);
        }
    }
}

pub fn getHosts(n: usize) -> Result<(Vec<String>, Vec<std::net::TcpListener>)> {
    let mut hosts = vec![];
    let mut listeners = vec![];
    for _ in 0..n {
        let l = match std::net::TcpListener::bind("127.0.0.1:0") {
            Ok(l) => l,
            Err(err) => match std::net::TcpListener::bind("[::1]:0") {
                Ok(l) => l,
                Err(err) => {
                    return Err(anyhow!("httptest: failed to listen on a port: {err}"));
                }
            },
        };
        let addr = l.local_addr()?;
        hosts.push(format!("{}{}", "http://", addr));
        listeners.push(l);
    }
    Ok((hosts, listeners))
}

pub fn startHTTPServer(listener: std::net::TcpListener, handler: &MuxRouter) -> HttpTestServer {
    // server = httptest.NewUnstartedServer(handler); server.Listener = listener; server.Start()
    let handle = tokio::spawn(acceptConnections(listener, handler.routes.clone()));
    HttpTestServer { handle: Some(handle) }
}

type Routes = Arc<parking_lot::Mutex<HashMap<String, HttpHandlerFunc>>>;

async fn acceptConnections(listener: std::net::TcpListener, routes: Routes) {
    use hyper::service::service_fn;
    use hyper_util::rt::TokioIo;
    if listener.set_nonblocking(true).is_err() {
        return;
    }
    let Ok(listener) = tokio::net::TcpListener::from_std(listener) else { return };
    loop {
        let Ok((stream, remote)) = listener.accept().await else { return };
        let routes = routes.clone();
        tokio::spawn(async move {
            let svc = service_fn(move |req| serveRequest(routes.clone(), remote, req));
            let conn = hyper::server::conn::http1::Builder::new().serve_connection(TokioIo::new(stream), svc);
            let _ = conn.with_upgrades().await;
        });
    }
}

async fn serveRequest(
    routes: Routes,
    remote: std::net::SocketAddr,
    mut req: hyper::Request<hyper::body::Incoming>,
) -> std::result::Result<hyper::Response<http_body_util::Full<bytes::Bytes>>, std::convert::Infallible> {
    let h = routes.lock().get(req.uri().path()).cloned();
    let mut resp = hyper::Response::new(http_body_util::Full::new(bytes::Bytes::new()));
    let Some(h) = h else {
        *resp.status_mut() = hyper::StatusCode::NOT_FOUND;
        return Ok(resp);
    };
    let (r, headRx) = gridRequest(&mut req, remote);
    let handler = tokio::spawn(async move { h(r).await });
    // 101 when the handler asked for the upgrade, otherwise the handler's own answer (the upgrade
    // closure, and with it headTx, is dropped when the handler finishes without using it)
    let (status, hdrs) = match headRx.await {
        Ok(hdrs) => (101u16, hdrs),
        Err(_) => {
            let out = handler.await.unwrap_or_else(|_| HttpResponse::status(500));
            (out.status, out.header)
        }
    };
    *resp.status_mut() = hyper::StatusCode::from_u16(status).unwrap_or(hyper::StatusCode::INTERNAL_SERVER_ERROR);
    for (k, v) in hdrs {
        let name = hyper::header::HeaderName::from_bytes(k.as_bytes());
        if let (Ok(n), Ok(v)) = (name, hyper::header::HeaderValue::from_str(&v)) {
            resp.headers_mut().append(n, v);
        }
    }
    Ok(resp)
}

// The grid request for a hyper request; the receiver gets the headers of the 101 reply when the handler upgrades.
// The handler runs for as long as an upgraded connection lives (like a Go handler that hijacked it): it signals the
// 101 reply through `headTx`, the connection arrives through hyper's upgrade future once the reply has been written.
fn gridRequest(
    req: &mut hyper::Request<hyper::body::Incoming>,
    remote: std::net::SocketAddr,
) -> (HttpRequest, tokio::sync::oneshot::Receiver<Vec<(String, String)>>) {
    use hyper_util::rt::TokioIo;
    let header: HashMap<String, String> = req
        .headers()
        .iter()
        .map(|(k, v)| (k.as_str().to_string(), String::from_utf8_lossy(v.as_bytes()).into_owned()))
        .collect();
    let onUpgrade = hyper::upgrade::on(&mut *req);
    let (headTx, headRx) = tokio::sync::oneshot::channel::<Vec<(String, String)>>();
    let upgrade: UpgradeFn = Box::new(move |hdrs: Vec<(String, String)>| {
        let _ = headTx.send(hdrs);
        Box::pin(async move {
            let up = onUpgrade.await?;
            let c: NetConn = Box::new(TokioIo::new(up));
            Ok(c)
        })
    });
    let r = HttpRequest {
        Method: req.method().to_string(),
        URL: req.uri().to_string(),
        RemoteAddr: remote.to_string(),
        Header: header,
        ctx: Ctx::background(),
        ProtoMajor: 1,
        ProtoMinor: 1,
        Host: req.headers().get("host").and_then(|v| v.to_str().ok()).unwrap_or("").to_string(),
        upgrade: parking_lot::Mutex::new(Some(upgrade)),
    };
    (r, headRx)
}

// net.Dialer
pub struct NetDialer {
    pub Timeout: Duration,
}

impl NetDialer {
    // (*net.Dialer).DialContext as a ContextDialer
    pub fn DialContext(&self) -> ContextDialer {
        let timeout = self.Timeout;
        ContextDialer(Arc::new(move |ctx: Ctx, network: String, address: String| {
            Box::pin(async move {
                // TODO(port): honour ctx cancellation, network ("tcp"/"tcp4"/"tcp6")
                let s = tokio::time::timeout(timeout, tokio::net::TcpStream::connect(address)).await??;
                let c: NetConn = Box::new(s);
                Ok(c)
            })
        }))
    }
}

pub fn dummyRequestValidate(r: &HttpRequest) -> Result<()> {
    Ok(())
}

pub fn dummyTokenValidate(token: &str) -> Result<()> {
    if token == "debug" {
        return Ok(());
    }
    Err(anyhow!("invalid token. want empty, got {token}"))
}

pub fn dummyNewToken() -> String {
    "debug".to_string()
}
