//! PORT OF go-src/cmd/routers.go (115 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use once_cell::sync::Lazy;
use std::sync::atomic::Ordering;
use crate::vendor::net_http as http;
use crate::vendor::mux; // mux
use crate::internal::grid;

// Composed function registering routers for only distributed Erasure setup.
pub fn registerDistErasureRouters(app: &'static AppState, router: &mut mux::Router, endpointServerPools: EndpointServerPools) {
    let lockGrid = app.infra.lock_grid.load_full();
    let commonGrid = app.infra.grid.load_full();

    // Register storage REST router only if its a distributed setup.
    registerStorageRESTHandlers(router, endpointServerPools, commonGrid.as_ref().unwrap(), &app.infra.drives);

    // Register peer REST router only if its a distributed setup.
    registerPeerRESTHandlers(router, commonGrid.as_ref().unwrap());

    // Register bootstrap REST router for distributed setups.
    registerBootstrapRESTHandlers(&app.rt, commonGrid.as_ref().unwrap());

    // Register distributed namespace lock routers.
    registerLockRESTHandlers(app, lockGrid.as_ref().unwrap());

    // Add lock grid to router
    router.Handle(grid::RouteLockPath, adminMiddleware(gridHandlerFunc(lockGrid.as_ref().unwrap().Handler(gridAuthReq())), &[noGZFlag, noObjLayerFlag]));

    // Add grid to router
    router.Handle(grid::RoutePath, adminMiddleware(gridHandlerFunc(commonGrid.as_ref().unwrap().Handler(gridAuthReq())), &[noGZFlag, noObjLayerFlag]));
}

// gridAuthReq adapts storageServerRequestValidate (net/http request) to the grid manager's AuthReqFn.
fn gridAuthReq() -> grid::AuthReqFn {
    Arc::new(|r: &grid::HttpRequest| -> Result<()> {
        let mut hr = http::NewRequest(&r.Method, &r.URL, None::<Box<dyn std::io::Read + Send>>)?;
        for (k, v) in r.Header.iter() {
            hr.Header.Set(k, v);
        }
        hr.RemoteAddr = r.RemoteAddr.clone();
        storageServerRequestValidate(&hr)
    })
}

// gridHandlerFunc adapts the grid manager's stand-in http handler to an http.HandlerFunc. The websocket upgrade
// (ws.UpgradeHTTP(req, w) in Go, which hijacks the connection) goes through the net_http ConnUpgrader of the writer:
// the 101 reply is written, the server hands the raw connection over and the handler then runs the grid on it for as
// long as the connection lives.
fn gridHandlerFunc(h: grid::HttpHandlerFunc) -> http::HandlerFunc {
    http::HandlerFunc::new(move |w: http::ResponseWriterHandle, r: http::Request| {
        let h = h.clone();
        async move {
            let mut header: HashMap<String, String> = HashMap::new();
            for (k, v) in r.Header.0.iter() {
                if !v.is_empty() {
                    header.insert(k.clone(), v.join(", "));
                }
            }
            let upgradeW = w.clone();
            let upgrade: grid::UpgradeFn = Box::new(move |hdrs: Vec<(String, String)>| {
                let mut w = upgradeW;
                for (k, v) in hdrs {
                    w.Header().Set(&k, v);
                }
                let up = http::Upgrade(&mut w);
                Box::pin(async move {
                    let up = up?.await?;
                    Ok(Box::new(grid::PrefixedConn::new(up.buffered, up.io)) as grid::NetConn)
                })
            });
            let greq = grid::HttpRequest {
                Method: r.Method.clone(),
                URL: r.URL.String(),
                RemoteAddr: r.RemoteAddr.clone(),
                Header: header,
                ctx: r.Context(),
                ProtoMajor: r.ProtoMajor,
                ProtoMinor: r.ProtoMinor,
                Host: r.Host.clone(),
                upgrade: parking_lot::Mutex::new(Some(upgrade)),
            };
            let resp = h(greq).await;
            for (k, v) in resp.header {
                w.Header().Set(&k, v);
            }
            w.WriteHeader(resp.status as i32);
        }
    })
}

// List of some generic middlewares which are applied for all incoming requests.
pub fn genericMiddlewares(app: &'static AppState) -> Vec<mux::MiddlewareFunc> {
    let (tele, rt) = (&app.tele, &app.rt);
    vec![
        // set x-amz-request-id header and others
        Arc::new(move |h: http::Handler| addCustomHeadersMiddleware(rt, h)) as mux::MiddlewareFunc,
        // The generic tracer needs to be the first middleware to catch all requests
        // returned early by any other middleware (but after the middleware that
        // sets the amz request id).
        Arc::new(move |h: http::Handler| httpTracerMiddleware(tele, h)),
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

// configureServer handler returns final handler for the http server.
pub fn configureServerHandler(endpointServerPools: EndpointServerPools) -> Result<http::Handler> {
    configureServerHandlerFor(app(), endpointServerPools)
}

// The same router over an explicit process state: the handlers and middlewares read the telemetry and lifecycle
// they are given, not the process-wide `app()`.
pub fn configureServerHandlerFor(app: &'static AppState, endpointServerPools: EndpointServerPools) -> Result<http::Handler> {
    // Initialize router. `SkipClean(true)` stops mux from
    // normalizing URL path s3.lite#3256
    let mut router = mux::NewRouter().SkipClean(true).UseEncodedPath();

    // Initialize distributed NS lock.
    if app.rt.is_dist_erasure.load(Ordering::SeqCst) {
        registerDistErasureRouters(app, &mut router, endpointServerPools);
    }

    // Add Admin router, all APIs are enabled in server mode.
    registerAdminRouter(app, &mut router, true);

    // Add healthCheck router
    registerHealthCheckRouter(app, &mut router);

    // Add server metrics router
    registerMetricsRouter(app, &mut router);

    // Add STS router always.
    registerSTSRouter(&mut router);

    // Add KMS router
    registerKMSRouter(app, &mut router);

    // Add API router
    registerAPIRouter(app, &router);

    router.Use(&genericMiddlewares(app));

    Ok(router.into())
}
