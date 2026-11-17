//! The router of the health endpoints: liveness, readiness and the cluster probes, GET and HEAD.
use super::rest_kit::RestReq;
use super::*;
use crate::prelude::*;
use axum::extract::{Request, State};
use axum::response::Response;
use axum::routing::get;

pub const healthCheckPath: &str = "/health";
pub const healthCheckClusterPath: &str = "/cluster";
pub const healthCheckClusterReadPath: &str = "/cluster/read";

async fn cluster(State(app): State<&'static AppState>, req: Request) -> Response {
    ClusterCheckHandler(app, RestReq::new(req)).await
}

async fn cluster_read(State(app): State<&'static AppState>, req: Request) -> Response {
    ClusterReadCheckHandler(app, RestReq::new(req)).await
}

async fn readiness(State(app): State<&'static AppState>, req: Request) -> Response {
    ReadinessCheckHandler(app, RestReq::new(req)).await
}

async fn liveness(State(app): State<&'static AppState>, req: Request) -> Response {
    LivenessCheckHandler(app, RestReq::new(req)).await
}

/// The router of the health endpoints (HEAD is answered by the GET handlers, which look at the method).
pub fn healthCheckRouter(app: &'static AppState) -> axum::Router {
    let path = |p: &str| format!("{healthCheckPathPrefix}{p}");
    axum::Router::new()
        .route(&path(healthCheckClusterPath), get(cluster))
        .route(&path(healthCheckClusterReadPath), get(cluster_read))
        .route(&path(healthCheckReadinessPath), get(readiness))
        .route(&path(healthCheckLivenessPath), get(liveness))
        .with_state(app)
}
