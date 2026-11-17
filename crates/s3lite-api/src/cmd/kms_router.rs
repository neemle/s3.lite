//! PORT OF go-src/cmd/kms-router.go (67 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::sync::LazyLock;

use crate::vendor::net_http as http;
use ::http::Method;
use super::rest_kit::routes::RouteTable;

pub static kmsPathPrefix: LazyLock<String> = LazyLock::new(|| format!("{}{}", sysReservedBucketPath, "/kms"));
pub const kmsAPIVersion: &str = "v1";
pub static kmsAPIVersionPrefix: LazyLock<String> = LazyLock::new(|| format!("{}{}", SlashSeparator, kmsAPIVersion));

#[derive(Clone, Copy)]
pub struct kmsAPIHandlers {
    /// The process state the handlers read (an explicit dependency instead of the `app()` accessor).
    pub app: &'static AppState,
}

impl kmsAPIHandlers {
    /// What authentication and authorization read: the IAM and configuration state of this handler set.
    pub fn auth(&self) -> AuthCtx<'static> {
        AuthCtx::of(self.app)
    }
}

// h! turns a method value `kmsAPI.Name` into an http::HandlerFunc that remembers its name.
macro_rules! h {
    ($api:expr_2021, $name:ident) => {{
        let api = $api;
        http::HandlerFunc::named(
            concat!("kmsAPIHandlers.", stringify!($name)),
            move |w, r| Box::pin(async move { api.$name(w, r).await }),
        )
    }};
}

/// The KMS API routes (`/minio/kms/v1/...`), served by axum; the handlers are still written for the net/http shim.
pub fn kmsRoutes(app: &'static AppState) -> axum::Router {
    let kmsAPI = kmsAPIHandlers { app };
    let mut kmsRouter = RouteTable::new(&kmsPathPrefix);

    let KMSVersions: Vec<String> = vec![
        kmsAPIVersionPrefix.clone(),
    ];

    for version in KMSVersions.iter() {
        // KMS Status APIs
        kmsRouter.route(&[Method::GET], &format!("{}{}", version, "/status")).handler(httpTraceAll(h!(kmsAPI, KMSStatusHandler)));
        kmsRouter.route(&[Method::GET], &format!("{}{}", version, "/metrics")).handler(httpTraceAll(h!(kmsAPI, KMSMetricsHandler)));
        kmsRouter.route(&[Method::GET], &format!("{}{}", version, "/apis")).handler(httpTraceAll(h!(kmsAPI, KMSAPIsHandler)));
        kmsRouter.route(&[Method::GET], &format!("{}{}", version, "/version")).handler(httpTraceAll(h!(kmsAPI, KMSVersionHandler)));
        // KMS Key APIs
        kmsRouter.route(&[Method::POST], &format!("{}{}", version, "/key/create")).handler(httpTraceAll(h!(kmsAPI, KMSCreateKeyHandler))).queries(&["key-id", "{key-id:.*}"]);
        kmsRouter.route(&[Method::GET], &format!("{}{}", version, "/key/list")).handler(httpTraceAll(h!(kmsAPI, KMSListKeysHandler))).queries(&["pattern", "{pattern:.*}"]);
        kmsRouter.route(&[Method::GET], &format!("{}{}", version, "/key/status")).handler(httpTraceAll(h!(kmsAPI, KMSKeyStatusHandler)));
    }

    kmsRouter.wrap_all(|h| httpTracerMiddleware(app, addCustomHeadersMiddleware(&app.rt, h)));
    kmsRouter.into_router()
}
