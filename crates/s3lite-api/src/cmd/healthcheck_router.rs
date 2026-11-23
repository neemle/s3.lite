//! The router of the health endpoints: liveness, readiness and the cluster probes, GET and HEAD.
use super::rest_kit::RestReq;
use crate::cmd::healthcheck_handler::{
    cluster_check_handler, cluster_read_check_handler, liveness_check_handler,
    readiness_check_handler,
};
use s3lite_services::cmd::{AppState, HEALTH_CHECK_LIVENESS_PATH, HEALTH_CHECK_PATH_PREFIX, HEALTH_CHECK_READINESS_PATH};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use axum::extract::{Request, State};
use axum::response::Response;
use axum::routing::get;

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
