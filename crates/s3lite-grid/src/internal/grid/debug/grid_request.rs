use crate::internal::grid::connection::ContextDialer;
use crate::internal::grid::grid::{NetConn, connect_ws};
use crate::internal::grid::manager::{
    HttpHandlerFunc, HttpRequest, Manager, ManagerOptions, ROUTE_PATH, UpgradeFn, new_manager,
};
use anyhow::anyhow;
use crate::prelude::Result;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use s3lite_ctx::Ctx;
use crate::internal::grid::debug::test_grid::TestGrid;
use crate::internal::grid::debug::http_test_server::HttpTestServer;
use crate::internal::grid::debug::mux_router::MuxRouter;
use crate::internal::grid::debug::routes::Routes;
use crate::internal::grid::debug::net_dialer::NetDialer;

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

// A step of the test harness that cannot be recovered from: the test stops with the reason.
pub(super) fn must<T, E: std::fmt::Display>(result: std::result::Result<T, E>, what: &str) -> T {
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
