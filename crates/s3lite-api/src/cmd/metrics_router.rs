//! PORT OF go-src/cmd/metrics-router.go (75 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::vendor::mux; // mux
use crate::vendor::net_http as http;
use crate::pkg::env;

pub const prometheusMetricsPathLegacy: &str = "/prometheus/metrics";
pub const prometheusMetricsV2ClusterPath: &str = "/v2/metrics/cluster";
pub const prometheusMetricsV2BucketPath: &str = "/v2/metrics/bucket";
pub const prometheusMetricsV2NodePath: &str = "/v2/metrics/node";
pub const prometheusMetricsV2ResourcePath: &str = "/v2/metrics/resource";

// Metrics v3 endpoints
pub const metricsV3Path: &str = "/metrics/v3";

// Standard env prometheus auth type
pub const EnvPrometheusAuthType: &str = "MINIO_PROMETHEUS_AUTH_TYPE";
pub const EnvPrometheusOpenMetrics: &str = "MINIO_PROMETHEUS_OPEN_METRICS";

pub type prometheusAuthType = String;

pub const prometheusJWT: &str = "jwt";
pub const prometheusPublic: &str = "public";

// registerMetricsRouter - add handler functions for metrics.
pub fn registerMetricsRouter(app: &'static AppState, router: &mut mux::Router) {
    let tele = &app.tele;
    // metrics router
    let metricsRouter = router.NewRoute().PathPrefix(sysReservedBucketPath).Subrouter();
    let authType: prometheusAuthType = env::Get(EnvPrometheusAuthType, prometheusJWT).to_lowercase();

    let mut auth: fn(http::Handler) -> http::Handler = AuthMiddleware;
    if authType == prometheusPublic {
        auth = NoAuthMiddleware;
    }

    metricsRouter.Handle(prometheusMetricsPathLegacy, auth(metricsHandler(tele)));
    metricsRouter.Handle(prometheusMetricsV2ClusterPath, auth(metricsServerHandler(tele)));
    metricsRouter.Handle(prometheusMetricsV2BucketPath, auth(metricsBucketHandler(tele)));
    metricsRouter.Handle(prometheusMetricsV2NodePath, auth(metricsNodeHandler(tele)));
    metricsRouter.Handle(prometheusMetricsV2ResourcePath, auth(metricsResourceHandler(tele)));

    // Metrics v3
    let metricsV3Server = newMetricsV3Server(tele, Arc::new(auth));
    let metricsV3Server = Arc::new(metricsV3Server);

    // Register metrics v3 handler. It also accepts an optional query
    // parameter `?list` - see handler for details.
    metricsRouter.Methods(&[http::MethodGet]).Path(&format!("{}{}", metricsV3Path, "{pathComps:.*}")).Handler(http::HandlerFunc::new(move |w: http::ResponseWriterHandle, r: http::Request| {
        metricsV3Server.ServeHTTP(w, r);
    }));
}
