//! The surfaces served next to the S3 front: admin (`/api/v1`), STS, internode, health and metrics, each an axum router
//! mounted by path prefix before the S3 front, which answers everything else.
#![warn(unused_must_use)]
use anyhow::anyhow;
use axum::http::header;
use crate::cmd::{console_router, metrics_router};
use crate::cmd::api_v1::admin_routes;
use crate::cmd::bootstrap_peer_server::register_bootstrap_rest_handlers;
use crate::cmd::console_router::CONSOLE_PREFIX;
use crate::cmd::healthcheck_router::health_check_router;
use crate::cmd::lock_rest_server::register_lock_rest_handlers;
use crate::cmd::peer_rest_server::{register_peer_rest_handlers, reply};
use crate::cmd::storage_rest_server::{register_storage_rest_handlers, storage_request_validate};
use crate::cmd::sts_handlers::sts_routes;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_rpc_proto::cmd::{PEER_REST_PREFIX, STORAGE_REST_PREFIX};
use s3lite_services::cmd::{AppState, AuthPorts, HEALTH_CHECK_PATH_PREFIX, PoolDecommissionControl, host};
use s3lite_types::cmd::endpoint::EndpointServerPools;
use s3lite_types::prelude::Result;
use s3lite_types::reloc::usage_cache::LegacyUsageCache;
use std::collections::HashMap;
use std::sync::Arc;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use crate::internal::grid;
use crate::internal::http as xhttp;
use super::rest_kit::{self, RestReq};
use axum::extract::State;
use futures::TryFutureExt;
use axum::response::{IntoResponse, Response};
use ::http::StatusCode;

// gridAuthReq adapts storageRequestValidate to the grid manager's AuthReqFn.
fn grid_auth_req(app: &'static AppState) -> grid::AuthReqFn {
    Arc::new(move |request: &grid::HttpRequest| -> Result<()> {
        let header = |name: &str| request.header.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str()).unwrap_or_default();
        storage_request_validate(&app.iam, header("authorization"), header("x-minio-time"))
    })
}

/// Go's canonical MIME header key (`sec-websocket-key` -> `Sec-Websocket-Key`): the grid reads the handshake by them.
fn canonical_header_key(key: &str) -> String {
    let mut upper = true;
    key.chars()
        .map(|character| {
            let out = if upper { character.to_ascii_uppercase() } else { character.to_ascii_lowercase() };
            upper = character == '-';
            out
        })
        .collect()
}

/// What the grid upgrade route needs.
#[derive(Clone)]
struct GridRoute {
    handler: grid::HttpHandlerFunc,
}

/// The one reply that the HTTP request of a grid connection gets: the 101 of the protocol switch, or the status the
/// grid refused the request with. Whoever takes the sender first answers.
#[derive(Clone)]
struct HandshakeReply {
    sender: Arc<parking_lot::Mutex<Option<tokio::sync::oneshot::Sender<Response>>>>,
}

impl HandshakeReply {
    fn new() -> (HandshakeReply, tokio::sync::oneshot::Receiver<Response>) {
        let (sender, receiver) = tokio::sync::oneshot::channel::<Response>();
        (HandshakeReply { sender: Arc::new(parking_lot::Mutex::new(Some(sender))) }, receiver)
    }

    /// Answers the request, unless it was answered already: the first answer is the only one.
    fn answer(&self, response: Response) {
        if let Some(sender) = self.sender.lock().take() {
            let _ = sender.send(response);
        }
    }

    fn response(status: u16, headers: &[(String, String)]) -> Response {
        let mut response = rest_kit::status_reply(status);
        for (name, value) in headers {
            rest_kit::set_header(&mut response, name, value);
        }
        response
    }

    /// The protocol switch of the grid: answers the request with the 101 and hands the raw connection over.
    fn upgrade(&self, metadata: &xhttp::ConnMeta) -> grid::UpgradeFn {
        let (reply, connection_meta) = (self.clone(), metadata.clone());
        Box::new(move |headers: Vec<(String, String)>| {
            // The 101 is only sent when the connection can be switched; the grid answers a connection that cannot with the
            // status of its own.
            let armed = connection_meta.take_upgrade().inspect(|_| reply.answer(Self::response(101, &headers)));
            // A connection that cannot be switched (HTTP/2) is the error of the future, the grid answers it with its own status.
            Box::pin(futures::future::ready(armed).and_then(|receiver| async move {
                let upgraded = receiver.await.map_err(|_| anyhow!("http: connection closed before the upgrade completed"))?;
                Ok(Box::new(grid::PrefixedConn::new(upgraded.buffered, upgraded.io)) as grid::NetConn)
            }))
        })
    }

    /// The request as the grid manager reads it, with the headers in Go's canonical spelling.
    fn grid_request(&self, request: &RestReq, metadata: &xhttp::ConnMeta) -> grid::HttpRequest {
        let mut header: HashMap<String, String> = HashMap::new();
        for (name, value) in request.headers.iter() {
            let value = String::from_utf8_lossy(value.as_bytes()).to_string();
            header.entry(canonical_header_key(name.as_str())).and_modify(|old| *old = format!("{old}, {value}")).or_insert(value);
        }
        grid::HttpRequest {
            method: request.method.to_string(),
            url: request.uri.path_and_query().map(|path| path.as_str().to_string()).unwrap_or_default(),
            remote_addr: request.remote.clone(),
            header,
            ctx: metadata.conn_ctx.clone(),
            proto_major: 1,
            proto_minor: 1,
            host: request.header("host").to_string(),
            upgrade: parking_lot::Mutex::new(Some(self.upgrade(metadata))),
        }
    }
}

/// The handshake and the 101 reply of a grid connection. The grid manager's handler drives the whole connection: it
/// validates the request, asks for the protocol switch (`upgrade`, which hands the 101 reply to the server) and then
/// runs the grid on the raw connection for as long as it lives.
async fn grid_upgrade(State(route): State<GridRoute>, req: axum::extract::Request) -> Response {
    let Some(metadata) = req.extensions().get::<xhttp::ConnMeta>().cloned() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let request = RestReq::new(req);
    let (reply, head) = HandshakeReply::new();
    let grid_request = reply.grid_request(&request, &metadata);
    let handler = route.handler.clone();
    tokio::spawn(async move {
        let answer = handler(grid_request).await;
        // A request the grid refused is answered with the status it chose; an upgraded connection already got its 101.
        reply.answer(HandshakeReply::response(answer.status, &answer.header));
    });
    let response = head.await.unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
    rest_kit::named("grid.Upgrade", response)
}

pub(crate) fn grid_route(path: &str, handler: grid::HttpHandlerFunc) -> axum::Router {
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
    // The boot starts the grids before it builds the surfaces: a surface without them is a boot that went wrong.
    let lock_grid = app.infra.lock_grid.load_full().expect("the lock grid is started before the internode surface");
    let common_grid = app.infra.grid.load_full().expect("the grid is started before the internode surface");

    let storage = register_storage_rest_handlers(app, endpoint_server_pools, &common_grid);
    let peer = register_peer_rest_handlers(app, &common_grid);
    register_bootstrap_rest_handlers(app.host_ports(), &common_grid);
    register_lock_rest_handlers(app, &lock_grid);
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

/// The web console: the static files of the front end under `/_console`. It belongs to the management surfaces (it shares
/// the listener and the origin of `/api/v1`) and is added by the boot when a console directory is given or found.
pub fn console_surface(root: std::path::PathBuf) -> xhttp::Surface {
    xhttp::Surface::new("console", &[CONSOLE_PREFIX], guarded_layers(console_router(root)))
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
    let host = app.host_ports();
    let mut surfaces = Vec::new();
    // Initialize distributed NS lock and the internode servers.
    if host.node.is_dist_erasure() {
        surfaces.push(internode_surface(app, endpoint_server_pools));
    }
    surfaces.extend(health_metrics_surfaces(app));
    // STS shares the root path with S3 and goes last.
    surfaces.push(sts_surface(app));
    (surfaces, management_surfaces(app))
}
