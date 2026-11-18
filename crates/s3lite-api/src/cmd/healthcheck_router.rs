//! The router of the health endpoints: liveness, readiness and the cluster probes, GET and HEAD.
use super::rest_kit::RestReq;
use super::*;
use axum::extract::{Request, State};
use axum::response::Response;
use axum::routing::get;

pub const HEALTH_CHECK_PATH: &str = "/health";
pub const HEALTH_CHECK_CLUSTER_PATH: &str = "/cluster";
pub const HEALTH_CHECK_CLUSTER_READ_PATH: &str = "/cluster/read";

async fn cluster(State(app): State<&'static AppState>, req: Request) -> Response {
    cluster_check_handler(app, RestReq::new(req)).await
}

async fn cluster_read(State(app): State<&'static AppState>, req: Request) -> Response {
    cluster_read_check_handler(app, RestReq::new(req)).await
}

async fn readiness(State(app): State<&'static AppState>, req: Request) -> Response {
    readiness_check_handler(app, RestReq::new(req)).await
}

async fn liveness(State(app): State<&'static AppState>, req: Request) -> Response {
    liveness_check_handler(app, RestReq::new(req)).await
}

/// The router of the health endpoints (HEAD is answered by the GET handlers, which look at the method).
pub fn health_check_router(app: &'static AppState) -> axum::Router {
    let path = |suffix: &str| format!("{HEALTH_CHECK_PATH_PREFIX}{suffix}");
    axum::Router::new()
        .route(&path(HEALTH_CHECK_CLUSTER_PATH), get(cluster))
        .route(&path(HEALTH_CHECK_CLUSTER_READ_PATH), get(cluster_read))
        .route(&path(HEALTH_CHECK_READINESS_PATH), get(readiness))
        .route(&path(HEALTH_CHECK_LIVENESS_PATH), get(liveness))
        .with_state(app)
}
