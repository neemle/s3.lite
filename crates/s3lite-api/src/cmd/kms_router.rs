//! PORT OF go-src/cmd/kms-router.go (67 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::sync::LazyLock;

use crate::vendor::net_http as http;
use ::http::Method;
use super::rest_kit::{self, routes::RouteTable};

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

// n! turns a method value `kmsAPI.Name` into a native route handler that remembers its name.
macro_rules! n {
    ($app:expr_2021, $api:expr_2021, $name:ident) => {{
        let api = $api;
        rest_kit::native($app, concat!("kmsAPIHandlers.", stringify!($name)), move |c| Box::pin(async move { api.$name(c).await }))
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
        kmsRouter.route(&[Method::GET], &format!("{}{}", version, "/status")).native(n!(app, kmsAPI, KMSStatusHandler));
        kmsRouter.route(&[Method::GET], &format!("{}{}", version, "/metrics")).native(n!(app, kmsAPI, KMSMetricsHandler));
        kmsRouter.route(&[Method::GET], &format!("{}{}", version, "/apis")).native(n!(app, kmsAPI, KMSAPIsHandler));
        kmsRouter.route(&[Method::GET], &format!("{}{}", version, "/version")).native(n!(app, kmsAPI, KMSVersionHandler));
        // KMS Key APIs
        kmsRouter.route(&[Method::POST], &format!("{}{}", version, "/key/create")).native(n!(app, kmsAPI, KMSCreateKeyHandler)).queries(&["key-id", "{key-id:.*}"]);
        kmsRouter.route(&[Method::GET], &format!("{}{}", version, "/key/list")).native(n!(app, kmsAPI, KMSListKeysHandler)).queries(&["pattern", "{pattern:.*}"]);
        kmsRouter.route(&[Method::GET], &format!("{}{}", version, "/key/status")).native(n!(app, kmsAPI, KMSKeyStatusHandler));
    }

    kmsRouter.traced(rest_kit::TraceCfg { app, internode: false });
    kmsRouter.into_router()
}
