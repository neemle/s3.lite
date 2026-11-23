//! PORT OF go-src/internal/grid/debug.go (181 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::internal::grid::{connection, manager, stream};
use crate::internal::grid::connection::ContextDialer;
use crate::internal::grid::grid::{NetConn, connect_ws};
use crate::internal::grid::manager::{
    HttpHandlerFunc, HttpRequest, Manager, ManagerOptions, ROUTE_PATH, UpgradeFn, new_manager,
};
use crate::prelude::Result;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use base64::Engine as _;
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
pub struct DebugMsg(pub i32);


pub const DEBUG_SHUTDOWN: DebugMsg = DebugMsg(0);
pub const DEBUG_KILL_INBOUND: DebugMsg = DebugMsg(1);
pub const DEBUG_KILL_OUTBOUND: DebugMsg = DebugMsg(2);
pub const DEBUG_SET_CONN_PING_DURATION: DebugMsg = DebugMsg(4);
pub const DEBUG_SET_CLIENT_PING_DURATION: DebugMsg = DebugMsg(5);
pub const DEBUG_BLOCK_INBOUND_MESSAGES: DebugMsg = DebugMsg(8);

// TestGrid contains a grid of servers for testing purposes.
// TODO(port): httptest.Server / net.Listener / mux.Router
pub struct TestGrid {
    pub servers: Vec<HttpTestServer>,
    pub listeners: Vec<std::net::TcpListener>,
    pub managers: Vec<Arc<Manager>>,
    pub mux: Vec<MuxRouter>,
    pub hosts: Vec<String>,
    pub cleanup_once: std::sync::Once,
    pub cancel: Ctx,
}

// httptest.Server: a plain HTTP/1.1 listener dispatching to the MuxRouter by path.
pub struct HttpTestServer {
    pub handle: Option<tokio::task::JoinHandle<()>>,
}
impl HttpTestServer {
    pub fn close(&self) {
        if let Some(handle) = &self.handle {
            handle.abort();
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
    pub fn handle(&self, path: &str, handler: HttpHandlerFunc) {
        self.routes.lock().insert(path.to_string(), handler);
    }
}

// SetupTestGrid creates a new grid for testing purposes.
// Select the number of hosts to create.
// Call (TestGrid).Cleanup() when done.
pub async fn setup_test_grid(n: usize) -> Result<TestGrid> {
    setup_test_grid_with_request_timeout(n, None).await
}

// SetupTestGridWithRequestTimeout is SetupTestGrid with the deadline of a single request that carries none
// (ManagerOptions::SingleRequestTimeout) set on every manager.
pub async fn setup_test_grid_with_request_timeout(n: usize, single_request_timeout: Option<Duration>) -> Result<TestGrid> {
    let (hosts, mut listeners) = get_hosts(n);
    let dialer = NetDialer;
    let ready = tokio::sync::watch::channel(false);
    let ctx = Ctx::background();
    let ctx = ctx.child(); let cancel = ctx.clone();
    let mut res = TestGrid {
        servers: vec![],
        listeners: vec![],
        managers: vec![],
        mux: vec![],
        hosts: hosts.clone(),
        cleanup_once: std::sync::Once::new(),
        cancel,
    };
    let listeners2: Vec<std::net::TcpListener> = listeners.drain(..).collect();
    for (i, listener) in listeners2.into_iter().enumerate() {
        let options = test_manager_options(hosts[i].clone(), &hosts, &dialer, &ready.1, single_request_timeout);
        res.add_server(must(new_manager(ctx.clone(), options), "the options of a test host are complete"), listener);
    }
    let _ = ready.0.send(true); // close(ready)
    for manager in &res.managers {
        for remote in manager.targets() {
            must(manager.connection(&remote).unwrap().wait_for_connect(ctx.clone()).await, "the test grid connects");
        }
    }
    Ok(res)
}

// The options of the manager of test host `host`; connections stay blocked until `ready` turns true.
fn test_manager_options(
    host: String,
    hosts: &[String],
    dialer: &NetDialer,
    ready: &tokio::sync::watch::Receiver<bool>,
    single_request_timeout: Option<Duration>,
) -> ManagerOptions {
    ManagerOptions {
        dialer: Some(connect_ws(Some(dialer.dial_context()), Arc::new(dummy_new_token), None)),
        local: host,
        hosts: hosts.to_vec(),
        auth_fn: Some(Arc::new(dummy_new_token)),
        auth_token: Some(Arc::new(dummy_token_validate)),
        block_connect: Some(ready.clone()),
        route_path: ROUTE_PATH.to_string(),
        single_request_timeout: single_request_timeout,
        ..Default::default()
    }
}

impl TestGrid {
    // Cleanup will clean up the test grid.
    pub fn cleanup(&self) {
        self.cancel.cancel();
        self.cleanup_once.call_once(|| {
            for manager in &self.managers {
                manager.debug_msg(DEBUG_SHUTDOWN, &[]);
            }
            for server in &self.servers {
                server.close();
            }
            // the listeners are closed when the TestGrid is dropped
        });
    }

    // addServer serves the manager on the listener.
    fn add_server(&mut self, manager: Arc<Manager>, listener: std::net::TcpListener) {
        let router = MuxRouter::new();
        router.handle(ROUTE_PATH, manager.handler(Arc::new(dummy_request_validate)));
        self.managers.push(manager);
        let l2 = must(listener.try_clone(), "a listener can be cloned");
        self.servers.push(start_http_server(listener, &router));
        self.listeners.push(l2);
        self.mux.push(router);
    }

}

// A step of the test harness that cannot be recovered from: the test stops with the reason.
fn must<T, E: std::fmt::Display>(result: std::result::Result<T, E>, what: &str) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("{what}: {error}"),
    }
}

// n loopback listeners on free ports and the host names (http://address) that name them.
pub fn get_hosts(n: usize) -> (Vec<String>, Vec<std::net::TcpListener>) {
    let mut hosts = vec![];
    let mut listeners = vec![];
    for _ in 0..n {
        let listener = must(std::net::TcpListener::bind("127.0.0.1:0"), "a free loopback port");
        let address = must(listener.local_addr(), "a bound listener has an address");
        hosts.push(format!("http://{address}"));
        listeners.push(listener);
    }
    (hosts, listeners)
}

pub fn start_http_server(listener: std::net::TcpListener, handler: &MuxRouter) -> HttpTestServer {
    // server = httptest.NewUnstartedServer(handler); server.Listener = listener; server.Start()
    let handle = tokio::spawn(accept_connections(listener, handler.routes.clone()));
    HttpTestServer { handle: Some(handle) }
}

type Routes = Arc<parking_lot::Mutex<HashMap<String, HttpHandlerFunc>>>;

async fn accept_connections(listener: std::net::TcpListener, routes: Routes) {
    use hyper::service::service_fn;
    use hyper_util::rt::TokioIo;
    must(listener.set_nonblocking(true), "a listener can be made non blocking");
    let listener = must(tokio::net::TcpListener::from_std(listener), "a listener joins the runtime");
    loop {
        let (stream, remote) = must(listener.accept().await, "the test listener accepts");
        let routes = routes.clone();
        tokio::spawn(async move {
            let svc = service_fn(move |request| serve_request(routes.clone(), remote, request));
            let connection = hyper::server::conn::http1::Builder::new().serve_connection(TokioIo::new(stream), svc);
            let _ = connection.with_upgrades().await;
        });
    }
}

async fn serve_request(
    routes: Routes,
    remote: std::net::SocketAddr,
    mut req: hyper::Request<hyper::body::Incoming>,
) -> std::result::Result<hyper::Response<http_body_util::Full<bytes::Bytes>>, std::convert::Infallible> {
    let route = routes.lock().get(req.uri().path()).cloned();
    let mut resp = hyper::Response::new(http_body_util::Full::new(bytes::Bytes::new()));
    let Some(route) = route else {
        *resp.status_mut() = hyper::StatusCode::NOT_FOUND;
        return Ok(resp);
    };
    let (request, head_rx) = grid_request(&mut req, remote);
    let handler = tokio::spawn(async move { route(request).await });
    // 101 when the handler asked for the upgrade, otherwise the handler's own answer (the upgrade
    // closure, and with it headTx, is dropped when the handler finishes without using it)
    let (status, hdrs) = match head_rx.await {
        Ok(hdrs) => (101u16, hdrs),
        Err(_) => {
            let out = must(handler.await, "the route handler is never aborted");
            (out.status, out.header)
        }
    };
    *resp.status_mut() = hyper::StatusCode::from_u16(status).unwrap_or(hyper::StatusCode::INTERNAL_SERVER_ERROR);
    for (k, value) in hdrs {
        let name = hyper::header::HeaderName::from_bytes(k.as_bytes());
        if let (Ok(n), Ok(value)) = (name, hyper::header::HeaderValue::from_str(&value)) {
            resp.headers_mut().append(n, value);
        }
    }
    Ok(resp)
}

// The grid request for a hyper request; the receiver gets the headers of the 101 reply when the handler upgrades.
// The handler runs for as long as an upgraded connection lives (like a Go handler that hijacked it): it signals the
// 101 reply through `headTx`, the connection arrives through hyper's upgrade future once the reply has been written.
fn grid_request(
    req: &mut hyper::Request<hyper::body::Incoming>,
    remote: std::net::SocketAddr,
) -> (HttpRequest, tokio::sync::oneshot::Receiver<Vec<(String, String)>>) {
    use hyper_util::rt::TokioIo;
    let header: HashMap<String, String> = req
        .headers()
        .iter()
        .map(|(k, value)| (k.as_str().to_string(), String::from_utf8_lossy(value.as_bytes()).into_owned()))
        .collect();
    let on_upgrade = hyper::upgrade::on(&mut *req);
    let (head_tx, head_rx) = tokio::sync::oneshot::channel::<Vec<(String, String)>>();
    let upgrade: UpgradeFn = Box::new(move |hdrs: Vec<(String, String)>| {
        let _ = head_tx.send(hdrs);
        Box::pin(async move {
            let up = must(on_upgrade.await, "the upgraded connection");
            let connection: NetConn = Box::new(TokioIo::new(up));
            Ok(connection)
        })
    });
    let request = HttpRequest {
        method: req.method().to_string(),
        url: req.uri().to_string(),
        remote_addr: remote.to_string(),
        header: header,
        ctx: Ctx::background(),
        proto_major: 1,
        proto_minor: 1,
        host: req.headers().get("host").and_then(|value| value.to_str().ok()).unwrap_or("").to_string(),
        upgrade: parking_lot::Mutex::new(Some(upgrade)),
    };
    (request, head_rx)
}

// net.Dialer: plain TCP; the dial of the grid has its own timeout.
pub struct NetDialer;

impl NetDialer {
    // (*net.Dialer).DialContext as a ContextDialer
    pub fn dial_context(&self) -> ContextDialer {
        ContextDialer(Arc::new(move |_ctx: Ctx, _network: String, address: String| {
            Box::pin(async move {
                let stream = tokio::net::TcpStream::connect(address).await?;
                let connection: NetConn = Box::new(stream);
                Ok(connection)
            })
        }))
    }
}

pub fn dummy_request_validate(_r: &HttpRequest) -> Result<()> {
    Ok(())
}

pub fn dummy_token_validate(token: &str) -> Result<()> {
    if token == "debug" {
        return Ok(());
    }
    Err(anyhow!("invalid token. want empty, got {token}"))
}

pub fn dummy_new_token() -> String {
    "debug".to_string()
}
