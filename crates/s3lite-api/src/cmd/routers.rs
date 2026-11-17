//! PORT OF go-src/cmd/routers.go (115 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use std::sync::LazyLock;
use std::sync::atomic::Ordering;
use crate::vendor::net_http as http;
use crate::vendor::mux; // mux
use crate::internal::grid;
use crate::internal::http as xhttp;
use super::rest_kit::{self, RestReq};
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use ::http::StatusCode;

// gridAuthReq adapts storageRequestValidate to the grid manager's AuthReqFn.
fn gridAuthReq() -> grid::AuthReqFn {
    Arc::new(|r: &grid::HttpRequest| -> Result<()> {
        let header = |name: &str| r.Header.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str()).unwrap_or_default();
        storageRequestValidate(header("authorization"), header("x-minio-time"))
    })
}

/// Go's canonical MIME header key (`sec-websocket-key` -> `Sec-Websocket-Key`): the grid reads the handshake by them.
fn canonicalHeaderKey(k: &str) -> String {
    let mut upper = true;
    k.chars()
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
async fn gridUpgrade(State(route): State<GridRoute>, req: axum::extract::Request) -> Response {
    let Some(meta) = req.extensions().get::<xhttp::ConnMeta>().cloned() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let r = RestReq::new(req);
    let mut header: HashMap<String, String> = HashMap::new();
    for (k, v) in r.headers.iter() {
        let v = String::from_utf8_lossy(v.as_bytes()).to_string();
        header.entry(canonicalHeaderKey(k.as_str())).and_modify(|old| *old = format!("{old}, {v}")).or_insert(v);
    }
    let upgradeMeta = meta.clone();
    let (headTx, headRx) = tokio::sync::oneshot::channel::<Response>();
    let headSlot = Arc::new(parking_lot::Mutex::new(Some(headTx)));
    let upgradeSlot = headSlot.clone();
    let upgrade: grid::UpgradeFn = Box::new(move |hdrs: Vec<(String, String)>| {
        let armed = upgradeMeta.take_upgrade();
        if let (Ok(_), Some(tx)) = (&armed, upgradeSlot.lock().take()) {
            let mut resp = rest_kit::status_reply(101);
            for (k, v) in &hdrs {
                rest_kit::set_header(&mut resp, k, v);
            }
            let _ = tx.send(resp);
        }
        Box::pin(async move {
            let up = armed?.await.map_err(|_| anyhow!("http: connection closed before the upgrade completed"))?;
            Ok(Box::new(grid::PrefixedConn::new(up.buffered, up.io)) as grid::NetConn)
        })
    });
    let greq = grid::HttpRequest {
        Method: r.method.to_string(),
        URL: r.uri.path_and_query().map(|p| p.as_str().to_string()).unwrap_or_default(),
        RemoteAddr: r.remote.clone(),
        Header: header,
        ctx: meta.conn_ctx.clone(),
        ProtoMajor: 1,
        ProtoMinor: 1,
        Host: r.header("host").to_string(),
        upgrade: parking_lot::Mutex::new(Some(upgrade)),
    };
    let handler = route.handler.clone();
    tokio::spawn(async move {
        let answer = handler(greq).await;
        // A request the grid refused is answered with the status it chose; an upgraded connection already got its 101.
        if let Some(tx) = headSlot.lock().take() {
            let mut resp = rest_kit::status_reply(answer.status);
            for (k, v) in &answer.header {
                rest_kit::set_header(&mut resp, k, v);
            }
            let _ = tx.send(resp);
        }
    });
    let resp = headRx.await.unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
    rest_kit::named("grid.Upgrade", resp)
}

fn gridRoute(path: &str, handler: grid::HttpHandlerFunc) -> axum::Router {
    axum::Router::new().route(path, axum::routing::any(gridUpgrade)).with_state(GridRoute { handler })
}

/// The layers every surface that is not S3 gets: the path guard and panic recovery.
fn guardedLayers(router: axum::Router) -> axum::Router {
    router.layer(axum::middleware::from_fn(rest_kit::bad_path_layer)).layer(tower_http::catch_panic::CatchPanicLayer::new())
}

/// The layers of a surface whose handlers are native: the guard, tracing and panic recovery (a bridged surface traces in
/// its handlers).
fn surfaceLayers(router: axum::Router, app: &'static AppState, internode: bool) -> axum::Router {
    let traced = router.layer(axum::middleware::from_fn(rest_kit::bad_path_layer)).layer(axum::middleware::from_fn_with_state(rest_kit::TraceCfg { app, internode }, rest_kit::trace_layer));
    traced.layer(tower_http::catch_panic::CatchPanicLayer::new())
}

/// The internode surface of a distributed setup: the storage, peer, bootstrap and lock servers and the two grid
/// upgrade paths. Its protocol is frozen (tier 1) and has nothing to do with S3.
pub fn internodeSurface(app: &'static AppState, endpointServerPools: EndpointServerPools) -> xhttp::Surface {
    let lockGrid = app.infra.lock_grid.load_full();
    let commonGrid = app.infra.grid.load_full();
    let (lockGrid, commonGrid) = (lockGrid.as_ref().unwrap(), commonGrid.as_ref().unwrap());

    let storage = registerStorageRESTHandlers(app, endpointServerPools, commonGrid);
    let peer = registerPeerRESTHandlers(app, commonGrid);
    registerBootstrapRESTHandlers(&app.rt, commonGrid);
    registerLockRESTHandlers(app, lockGrid);
    let router = storage
        .merge(peer)
        .merge(gridRoute(grid::RouteLockPath, lockGrid.Handler(gridAuthReq())))
        .merge(gridRoute(grid::RoutePath, commonGrid.Handler(gridAuthReq())));
    xhttp::Surface::new("internode", &[storageRESTPrefix, peerRESTPrefix, "/minio/grid/"], surfaceLayers(router, app, true))
}

/// The health and metrics surfaces.
pub fn healthMetricsSurfaces(app: &'static AppState) -> Vec<xhttp::Surface> {
    vec![
        xhttp::Surface::new("health", &[healthCheckPathPrefix], surfaceLayers(healthCheckRouter(app), app, false)),
        xhttp::Surface::new("metrics", &["/minio/v2/metrics/", "/minio/prometheus/metrics", "/minio/metrics/v3"], surfaceLayers(metricsRouter(app), app, false)),
    ]
}

/// The management surfaces: the admin API and the KMS API. They are independent of the S3 protocol and can be served on a
/// listener of their own (`--admin-address`); by default they share the S3 listener, told apart by their path prefix.
/// The authentication is the SigV4 check the handlers do (existing mc and madmin clients keep working).
pub fn managementSurfaces(app: &'static AppState) -> Vec<xhttp::Surface> {
    vec![
        xhttp::Surface::new("admin", &["/minio/admin/", "/api/v1/"], guardedLayers(adminRoutes(app, true))),
        xhttp::Surface::new("kms", &["/minio/kms/"], guardedLayers(kmsRoutes(app))),
    ]
}

/// STS (the AWS STS compatible API): `POST /` on the S3 endpoint, claimed by the routes' own matching rules.
pub fn stsSurface(app: &'static AppState) -> xhttp::Surface {
    let (router, claim) = stsRoutes(app);
    let filter: xhttp::ClaimFn = Arc::new(move |method, uri, headers| claim.matches(&rest_kit::routes::RouteReq { method, uri, headers }));
    xhttp::Surface::filtered("sts", &["/"], filter, guardedLayers(router))
}

/// The surfaces the server serves next to the S3 handler, in the order they are asked. Each is its own router; the
/// server mounts them on the listener by path prefix. The management surfaces are separate so that the boot code can
/// serve them on their own listener.
pub fn configureSurfaces(app: &'static AppState, endpointServerPools: EndpointServerPools) -> (Vec<xhttp::Surface>, Vec<xhttp::Surface>) {
    let mut surfaces = Vec::new();
    // Initialize distributed NS lock and the internode servers.
    if app.rt.is_dist_erasure.load(Ordering::SeqCst) {
        surfaces.push(internodeSurface(app, endpointServerPools));
    }
    surfaces.extend(healthMetricsSurfaces(app));
    // STS shares the root path with S3 and goes last.
    surfaces.push(stsSurface(app));
    (surfaces, managementSurfaces(app))
}

// List of some generic middlewares which are applied for all incoming requests.
pub fn genericMiddlewares(app: &'static AppState) -> Vec<mux::MiddlewareFunc> {
    let (tele, rt) = (&app.tele, &app.rt);
    vec![
        // set x-amz-request-id header and others
        Arc::new(move |h: http::Handler| addCustomHeadersMiddleware(rt, h)) as mux::MiddlewareFunc,
        // accept the neutral x-s3lite-* spelling of the client-facing request headers
        Arc::new(aliasRequestHeadersMiddleware),
        // The generic tracer needs to be the first middleware to catch all requests
        // returned early by any other middleware (but after the middleware that
        // sets the amz request id).
        Arc::new(move |h: http::Handler| httpTracerMiddleware(app, h)),
        // Auth middleware verifies incoming authorization headers and routes them
        // accordingly. Client receives a HTTP error for invalid/unsupported
        // signatures.
        //
        // Validates all incoming requests to have a valid date header.
        Arc::new(move |h: http::Handler| setAuthMiddleware(tele, h)),
        // Redirect some pre-defined browser request paths to a static location
        // prefix.
        Arc::new(move |h: http::Handler| setBrowserRedirectMiddleware(app, h)),
        // Adds 'crossdomain.xml' policy middleware to serve legacy flash clients.
        Arc::new(move |h: http::Handler| setCrossDomainPolicyMiddleware(rt, h)),
        // Limits all body and header sizes to a maximum fixed limit
        Arc::new(move |h: http::Handler| setRequestLimitMiddleware(tele, h)),
        // Validate all the incoming requests.
        Arc::new(move |h: http::Handler| setRequestValidityMiddleware(app, h)),
        // Add upload forwarding middleware for site replication
        Arc::new(move |h: http::Handler| setUploadForwardingMiddleware(app, h)),
        // Add bucket forwarding middleware
        Arc::new(move |h: http::Handler| setBucketForwardingMiddleware(app, h)),
        // Add new middlewares here.
    ]
}

// configureServerHandlerFor returns the final handler for the http server: the handlers and middlewares read the
// state they are given, not the process-wide `app()`.
pub fn configureServerHandlerFor(app: &'static AppState) -> Result<http::Handler> {
    // Initialize router. `SkipClean(true)` stops mux from
    // normalizing URL path s3.lite#3256
    let mut router = mux::NewRouter().SkipClean(true).UseEncodedPath();

    // Add API router
    registerAPIRouter(app, &router);

    router.Use(&genericMiddlewares(app));

    Ok(router.into())
}
