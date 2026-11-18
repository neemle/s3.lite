//! The surfaces served next to the S3 front: admin (`/api/v1`), STS, internode, health and metrics, each an axum router
//! mounted by path prefix before the S3 front, which answers everything else.
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use std::sync::atomic::Ordering;
use crate::internal::grid;
use crate::internal::http as xhttp;
use super::rest_kit::{self, RestReq};
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use ::http::StatusCode;

// gridAuthReq adapts storageRequestValidate to the grid manager's AuthReqFn.
fn grid_auth_req(app: &'static AppState) -> grid::AuthReqFn {
    Arc::new(move |r: &grid::HttpRequest| -> Result<()> {
        let header = |name: &str| r.header.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str()).unwrap_or_default();
        storage_request_validate(&app.iam, header("authorization"), header("x-minio-time"))
    })
}

/// Go's canonical MIME header key (`sec-websocket-key` -> `Sec-Websocket-Key`): the grid reads the handshake by them.
fn canonical_header_key(key: &str) -> String {
    let mut upper = true;
    key.chars()
        .map(|c| {
            let out = if upper { c.to_ascii_uppercase() } else { c.to_ascii_lowercase() };
            upper = c == '-';
            out
        })
        .collect()
}

/// What the grid upgrade route needs.
#[derive(Clone)]
struct GridRoute {
    handler: grid::HttpHandlerFunc,
}

/// The handshake and the 101 reply of a grid connection. The grid manager's handler drives the whole connection: it
/// validates the request, asks for the protocol switch (`upgrade`, which hands the 101 reply to the server) and then
/// runs the grid on the raw connection for as long as it lives.
async fn grid_upgrade(State(route): State<GridRoute>, req: axum::extract::Request) -> Response {
    let Some(metadata) = req.extensions().get::<xhttp::ConnMeta>().cloned() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let r = RestReq::new(req);
    let mut header: HashMap<String, String> = HashMap::new();
    for (k, v) in r.headers.iter() {
        let v = String::from_utf8_lossy(v.as_bytes()).to_string();
        header.entry(canonical_header_key(k.as_str())).and_modify(|old| *old = format!("{old}, {v}")).or_insert(v);
    }
    let upgrade_meta = metadata.clone();
    let (head_tx, head_rx) = tokio::sync::oneshot::channel::<Response>();
    let head_slot = Arc::new(parking_lot::Mutex::new(Some(head_tx)));
    let upgrade_slot = head_slot.clone();
    let upgrade: grid::UpgradeFn = Box::new(move |hdrs: Vec<(String, String)>| {
        let armed = upgrade_meta.take_upgrade();
        if let (Ok(_), Some(sender)) = (&armed, upgrade_slot.lock().take()) {
            let mut resp = rest_kit::status_reply(101);
            for (k, v) in &hdrs {
                rest_kit::set_header(&mut resp, k, v);
            }
            let _ = sender.send(resp);
        }
        Box::pin(async move {
            let up = armed?.await.map_err(|_| anyhow!("http: connection closed before the upgrade completed"))?;
            Ok(Box::new(grid::PrefixedConn::new(up.buffered, up.io)) as grid::NetConn)
        })
    });
    let greq = grid::HttpRequest {
        method: r.method.to_string(),
        url: r.uri.path_and_query().map(|p| p.as_str().to_string()).unwrap_or_default(),
        remote_addr: r.remote.clone(),
        header: header,
        ctx: metadata.conn_ctx.clone(),
        proto_major: 1,
        proto_minor: 1,
        host: r.header("host").to_string(),
        upgrade: parking_lot::Mutex::new(Some(upgrade)),
    };
    let handler = route.handler.clone();
    tokio::spawn(async move {
        let answer = handler(greq).await;
        // A request the grid refused is answered with the status it chose; an upgraded connection already got its 101.
        if let Some(sender) = head_slot.lock().take() {
            let mut resp = rest_kit::status_reply(answer.status);
            for (k, v) in &answer.header {
                rest_kit::set_header(&mut resp, k, v);
            }
            let _ = sender.send(resp);
        }
    });
    let resp = head_rx.await.unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
    rest_kit::named("grid.Upgrade", resp)
}

fn grid_route(path: &str, handler: grid::HttpHandlerFunc) -> axum::Router {
    axum::Router::new().route(path, axum::routing::any(grid_upgrade)).with_state(GridRoute { handler })
}

/// The layers every surface that is not S3 gets: the path guard and panic recovery.
fn guarded_layers(router: axum::Router) -> axum::Router {
    router.layer(axum::middleware::from_fn(rest_kit::bad_path_layer)).layer(tower_http::catch_panic::CatchPanicLayer::new())
}

/// The layers of a surface whose handlers are native: the guard, tracing and panic recovery (a bridged surface traces in
/// its handlers).
fn surface_layers(router: axum::Router, app: &'static AppState, internode: bool) -> axum::Router {
    let traced = router.layer(axum::middleware::from_fn(rest_kit::bad_path_layer)).layer(axum::middleware::from_fn_with_state(rest_kit::TraceCfg { app, internode }, rest_kit::trace_layer));
    traced.layer(tower_http::catch_panic::CatchPanicLayer::new())
}

/// The internode surface of a distributed setup: the storage, peer, bootstrap and lock servers and the two grid
/// upgrade paths. Its protocol is frozen (tier 1) and has nothing to do with S3.
pub(crate) fn internode_surface(app: &'static AppState, endpoint_server_pools: EndpointServerPools) -> xhttp::Surface {
    let lock_grid = app.infra.lock_grid.load_full();
    let common_grid = app.infra.grid.load_full();
    let (lock_grid, common_grid) = (lock_grid.as_ref().unwrap(), common_grid.as_ref().unwrap());

    let storage = register_storage_rest_handlers(app, endpoint_server_pools, common_grid);
    let peer = register_peer_rest_handlers(app, common_grid);
    register_bootstrap_rest_handlers(&app.rt, common_grid);
    register_lock_rest_handlers(app, lock_grid);
    let router = storage
        .merge(peer)
        .merge(grid_route(grid::ROUTE_LOCK_PATH, lock_grid.handler(grid_auth_req(app))))
        .merge(grid_route(grid::ROUTE_PATH, common_grid.handler(grid_auth_req(app))));
    xhttp::Surface::new("internode", &[STORAGE_REST_PREFIX, PEER_REST_PREFIX, "/minio/grid/"], surface_layers(router, app, true))
}

/// The health and metrics surfaces.
pub(crate) fn health_metrics_surfaces(app: &'static AppState) -> Vec<xhttp::Surface> {
    vec![
        xhttp::Surface::new("health", &[HEALTH_CHECK_PATH_PREFIX], surface_layers(health_check_router(app), app, false)),
        xhttp::Surface::new("metrics", &["/minio/v2/metrics/", "/minio/prometheus/metrics", "/minio/metrics/v3"], surface_layers(metrics_router(app), app, false)),
    ]
}

/// The management surface: the admin API (`/api/v1/`, with the KMS API). It is independent of the S3 protocol and can be
/// served on a listener of its own (`--admin-address`); by default it shares the S3 listener, told apart by its path
/// prefix. The authentication is the SigV4 check the handlers do.
pub fn management_surfaces(app: &'static AppState) -> Vec<xhttp::Surface> {
    vec![xhttp::Surface::new("admin", &["/api/v1/", s3lite_sitepb::SERVICE_PREFIX], guarded_layers(admin_routes(app)))]
}

/// STS (the AWS STS compatible API): `POST /` on the S3 endpoint, claimed by the routes' own matching rules.
pub(crate) fn sts_surface(app: &'static AppState) -> xhttp::Surface {
    let (router, claim) = sts_routes(app);
    let filter: xhttp::ClaimFn = Arc::new(move |method, uri, headers| claim.matches(&rest_kit::routes::RouteReq { method, uri, headers }));
    xhttp::Surface::filtered("sts", &["/"], filter, guarded_layers(router))
}

/// The surfaces the server serves next to the S3 front, in the order they are asked. Each is its own router; the
/// server mounts them on the listener by path prefix. The management surfaces are separate so that the boot code can
/// serve them on their own listener.
pub fn configure_surfaces(app: &'static AppState, endpoint_server_pools: EndpointServerPools) -> (Vec<xhttp::Surface>, Vec<xhttp::Surface>) {
    let mut surfaces = Vec::new();
    // Initialize distributed NS lock and the internode servers.
    if app.rt.is_dist_erasure.load(Ordering::SeqCst) {
        surfaces.push(internode_surface(app, endpoint_server_pools));
    }
    surfaces.extend(health_metrics_surfaces(app));
    // STS shares the root path with S3 and goes last.
    surfaces.push(sts_surface(app));
    (surfaces, management_surfaces(app))
}
