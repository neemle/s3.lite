//! PORT OF go-src/cmd/healthcheck-router.go (53 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::vendor::net_http as http;
use crate::vendor::mux;

pub const healthCheckPath: &str = "/health";
pub const healthCheckLivenessPath: &str = "/live";
pub const healthCheckReadinessPath: &str = "/ready";
pub const healthCheckClusterPath: &str = "/cluster";
pub const healthCheckClusterReadPath: &str = "/cluster/read";
pub const healthCheckPathPrefix: &str = "/minio/health"; // minioReservedBucketPath + healthCheckPath

// registerHealthCheckRouter - add handler functions for liveness and readiness routes.
pub fn registerHealthCheckRouter(router: &mut mux::Router) {
    // Healthcheck router
    let mut healthRouter = router.PathPrefix(healthCheckPathPrefix).Subrouter();

    // Cluster check handler to verify cluster is active
    healthRouter.Methods(&[http::MethodGet]).Path(healthCheckClusterPath).HandlerFunc(httpTraceAll(http::HandlerFunc::from_async(|w, r| Box::pin(ClusterCheckHandler(w, r)))));
    healthRouter.Methods(&[http::MethodHead]).Path(healthCheckClusterPath).HandlerFunc(httpTraceAll(http::HandlerFunc::from_async(|w, r| Box::pin(ClusterCheckHandler(w, r)))));
    healthRouter.Methods(&[http::MethodGet]).Path(healthCheckClusterReadPath).HandlerFunc(httpTraceAll(http::HandlerFunc::from_async(|w, r| Box::pin(ClusterReadCheckHandler(w, r)))));
    healthRouter.Methods(&[http::MethodHead]).Path(healthCheckClusterReadPath).HandlerFunc(httpTraceAll(http::HandlerFunc::from_async(|w, r| Box::pin(ClusterReadCheckHandler(w, r)))));

    // Liveness handler
    healthRouter.Methods(&[http::MethodGet]).Path(healthCheckLivenessPath).HandlerFunc(httpTraceAll(http::HandlerFunc::from_async(|w, r| Box::pin(LivenessCheckHandler(w, r)))));
    healthRouter.Methods(&[http::MethodHead]).Path(healthCheckLivenessPath).HandlerFunc(httpTraceAll(http::HandlerFunc::from_async(|w, r| Box::pin(LivenessCheckHandler(w, r)))));

    // Readiness handler
    healthRouter.Methods(&[http::MethodGet]).Path(healthCheckReadinessPath).HandlerFunc(httpTraceAll(http::HandlerFunc::from_async(|w, r| Box::pin(ReadinessCheckHandler(w, r)))));
    healthRouter.Methods(&[http::MethodHead]).Path(healthCheckReadinessPath).HandlerFunc(httpTraceAll(http::HandlerFunc::from_async(|w, r| Box::pin(ReadinessCheckHandler(w, r)))));
}
