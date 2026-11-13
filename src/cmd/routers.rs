//! PORT OF go-src/cmd/routers.go (115 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
use super::*;
use crate::prelude::*;
use once_cell::sync::Lazy;
use std::sync::atomic::Ordering;
use crate::vendor::net_http as http;
use crate::vendor::mux; // github.com/minio/mux
use crate::internal::grid;

// Composed function registering routers for only distributed Erasure setup.
pub fn registerDistErasureRouters(router: &mut mux::Router, endpointServerPools: EndpointServerPools) {
    let lockGrid = globalLockGrid.load_full();
    let commonGrid = globalGrid.load_full();

    // Register storage REST router only if its a distributed setup.
    registerStorageRESTHandlers(router, endpointServerPools, commonGrid.as_ref().unwrap());

    // Register peer REST router only if its a distributed setup.
    registerPeerRESTHandlers(router, commonGrid.as_ref().unwrap());

    // Register bootstrap REST router for distributed setups.
    registerBootstrapRESTHandlers(commonGrid.as_ref().unwrap());

    // Register distributed namespace lock routers.
    registerLockRESTHandlers(lockGrid.as_ref().unwrap());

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

// gridHandlerFunc adapts the grid manager's stand-in http handler to an http.HandlerFunc.
// TODO(port): the websocket upgrade (hijack) is not wired through the net_http ResponseWriter yet.
fn gridHandlerFunc(h: grid::HttpHandlerFunc) -> http::HandlerFunc {
    http::HandlerFunc::new(move |w: http::ResponseWriterHandle, r: http::Request| {
        let h = h.clone();
        async move {
            let mut header: HashMap<String, String> = HashMap::new();
            for (k, v) in r.Header.0.iter() {
                if let Some(v) = v.first() {
                    header.insert(k.clone(), v.clone());
                }
            }
            let greq = grid::HttpRequest {
                Method: r.Method.clone(),
                URL: r.URL.String(),
                RemoteAddr: r.RemoteAddr.clone(),
                Header: header,
                ctx: r.Context(),
                upgrade: parking_lot::Mutex::new(None),
            };
            let resp = h(greq).await;
            w.WriteHeader(resp.status as i32);
        }
    })
}

// List of some generic middlewares which are applied for all incoming requests.
pub static globalMiddlewares: Lazy<Vec<mux::MiddlewareFunc>> = Lazy::new(|| {
    vec![
        // set x-amz-request-id header and others
        Arc::new(addCustomHeadersMiddleware) as mux::MiddlewareFunc,
        // The generic tracer needs to be the first middleware to catch all requests
        // returned early by any other middleware (but after the middleware that
        // sets the amz request id).
        Arc::new(httpTracerMiddleware),
        // Auth middleware verifies incoming authorization headers and routes them
        // accordingly. Client receives a HTTP error for invalid/unsupported
        // signatures.
        //
        // Validates all incoming requests to have a valid date header.
        Arc::new(setAuthMiddleware),
        // Redirect some pre-defined browser request paths to a static location
        // prefix.
        Arc::new(setBrowserRedirectMiddleware),
        // Adds 'crossdomain.xml' policy middleware to serve legacy flash clients.
        Arc::new(setCrossDomainPolicyMiddleware),
        // Limits all body and header sizes to a maximum fixed limit
        Arc::new(setRequestLimitMiddleware),
        // Validate all the incoming requests.
        Arc::new(setRequestValidityMiddleware),
        // Add upload forwarding middleware for site replication
        Arc::new(setUploadForwardingMiddleware),
        // Add bucket forwarding middleware
        Arc::new(setBucketForwardingMiddleware),
        // Add new middlewares here.
    ]
});

// configureServer handler returns final handler for the http server.
pub fn configureServerHandler(endpointServerPools: EndpointServerPools) -> Result<http::Handler> {
    // Initialize router. `SkipClean(true)` stops minio/mux from
    // normalizing URL path minio/minio#3256
    let mut router = mux::NewRouter().SkipClean(true).UseEncodedPath();

    // Initialize distributed NS lock.
    if globalIsDistErasure.load(Ordering::SeqCst) {
        registerDistErasureRouters(&mut router, endpointServerPools);
    }

    // Add Admin router, all APIs are enabled in server mode.
    registerAdminRouter(&mut router, true);

    // Add healthCheck router
    registerHealthCheckRouter(&mut router);

    // Add server metrics router
    registerMetricsRouter(&mut router);

    // Add STS router always.
    registerSTSRouter(&mut router);

    // Add KMS router
    registerKMSRouter(&mut router);

    // Add API router
    registerAPIRouter(&router);

    router.Use(&globalMiddlewares);

    Ok(router.into())
}
