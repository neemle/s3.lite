//! PORT OF go-src/cmd/kms-router.go (67 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::sync::LazyLock;

use crate::internal::logger;
use crate::vendor::gzhttp; // github.com/klauspost/compress/gzhttp
use crate::vendor::mux;
use crate::vendor::net_http as http;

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

// registerKMSRouter - Registers KMS APIs
pub fn registerKMSRouter(app: &'static AppState, router: &mut mux::Router) {
    let kmsAPI = kmsAPIHandlers { app };
    let mut kmsRouter = router.PathPrefix(&kmsPathPrefix).Subrouter();

    let KMSVersions: Vec<String> = vec![
        kmsAPIVersionPrefix.clone(),
    ];

    let gz = match gzhttp::NewWrapper(&[gzhttp::MinSize(1000), gzhttp::CompressionLevel(flate2::Compression::fast().level())]) {
        Ok(gz) => gz,
        Err(err) => {
            // Static params, so this is very unlikely.
            logger::Fatal(&err, "Unable to initialize server", &[]);
            unreachable!()
        }
    };

    for version in KMSVersions.iter() {
        // KMS Status APIs
        kmsRouter.Methods(&[http::MethodGet]).Path(&format!("{}{}", version, "/status")).HandlerFunc(gz(httpTraceAll(h!(kmsAPI, KMSStatusHandler))));
        kmsRouter.Methods(&[http::MethodGet]).Path(&format!("{}{}", version, "/metrics")).HandlerFunc(gz(httpTraceAll(h!(kmsAPI, KMSMetricsHandler))));
        kmsRouter.Methods(&[http::MethodGet]).Path(&format!("{}{}", version, "/apis")).HandlerFunc(gz(httpTraceAll(h!(kmsAPI, KMSAPIsHandler))));
        kmsRouter.Methods(&[http::MethodGet]).Path(&format!("{}{}", version, "/version")).HandlerFunc(gz(httpTraceAll(h!(kmsAPI, KMSVersionHandler))));
        // KMS Key APIs
        kmsRouter.Methods(&[http::MethodPost]).Path(&format!("{}{}", version, "/key/create")).HandlerFunc(gz(httpTraceAll(h!(kmsAPI, KMSCreateKeyHandler)))).Queries(&["key-id", "{key-id:.*}"]);
        kmsRouter.Methods(&[http::MethodGet]).Path(&format!("{}{}", version, "/key/list")).HandlerFunc(gz(httpTraceAll(h!(kmsAPI, KMSListKeysHandler)))).Queries(&["pattern", "{pattern:.*}"]);
        kmsRouter.Methods(&[http::MethodGet]).Path(&format!("{}{}", version, "/key/status")).HandlerFunc(gz(httpTraceAll(h!(kmsAPI, KMSKeyStatusHandler))));
    }

    // If none of the routes match add default error handler routes
    kmsRouter.NotFoundHandler = Some(httpTraceAll(http::HandlerFunc::from_async(move |w, r| Box::pin(errorResponseHandler(app, w, r)))));
    kmsRouter.MethodNotAllowedHandler = Some(httpTraceAll(methodNotAllowedHandler(app, "KMS")));
}
