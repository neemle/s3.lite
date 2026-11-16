//! PORT OF go-src/cmd/healthcheck-router.go (53 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::vendor::net_http as http;
use crate::vendor::mux;

pub const healthCheckPath: &str = "/health";
pub const healthCheckClusterPath: &str = "/cluster";
pub const healthCheckClusterReadPath: &str = "/cluster/read";

// registerHealthCheckRouter - add handler functions for liveness and readiness routes.
pub fn registerHealthCheckRouter(app: &'static AppState, router: &mut mux::Router) {
    // Healthcheck router
    let mut healthRouter = router.PathPrefix(healthCheckPathPrefix).Subrouter();

    // Cluster check handler to verify cluster is active
    healthRouter.Methods(&[http::MethodGet]).Path(healthCheckClusterPath).HandlerFunc(httpTraceAll(http::HandlerFunc::from_async(move |w, r| Box::pin(ClusterCheckHandler(app, w, r)))));
    healthRouter.Methods(&[http::MethodHead]).Path(healthCheckClusterPath).HandlerFunc(httpTraceAll(http::HandlerFunc::from_async(move |w, r| Box::pin(ClusterCheckHandler(app, w, r)))));
    healthRouter.Methods(&[http::MethodGet]).Path(healthCheckClusterReadPath).HandlerFunc(httpTraceAll(http::HandlerFunc::from_async(move |w, r| Box::pin(ClusterReadCheckHandler(app, w, r)))));
    healthRouter.Methods(&[http::MethodHead]).Path(healthCheckClusterReadPath).HandlerFunc(httpTraceAll(http::HandlerFunc::from_async(move |w, r| Box::pin(ClusterReadCheckHandler(app, w, r)))));

    // Liveness handler
    healthRouter.Methods(&[http::MethodGet]).Path(healthCheckLivenessPath).HandlerFunc(httpTraceAll(http::HandlerFunc::from_async(move |w, r| Box::pin(LivenessCheckHandler(app, w, r)))));
    healthRouter.Methods(&[http::MethodHead]).Path(healthCheckLivenessPath).HandlerFunc(httpTraceAll(http::HandlerFunc::from_async(move |w, r| Box::pin(LivenessCheckHandler(app, w, r)))));

    // Readiness handler
    healthRouter.Methods(&[http::MethodGet]).Path(healthCheckReadinessPath).HandlerFunc(httpTraceAll(http::HandlerFunc::from_async(move |w, r| Box::pin(ReadinessCheckHandler(app, w, r)))));
    healthRouter.Methods(&[http::MethodHead]).Path(healthCheckReadinessPath).HandlerFunc(httpTraceAll(http::HandlerFunc::from_async(move |w, r| Box::pin(ReadinessCheckHandler(app, w, r)))));
}
