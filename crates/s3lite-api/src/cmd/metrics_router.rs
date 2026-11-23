//! The router of the metrics endpoints (`/minio/v2/metrics/...`, `/minio/prometheus/metrics`, `/minio/metrics/v3/...`).
//! The scrape needs a prometheus bearer token unless `S3LITE_PROMETHEUS_AUTH_TYPE` is `public`.
use super::rest_kit::{RestReq, json_error, named, set_header};
use crate::cmd::metrics_v3_handler::{MetricsV3Server, new_metrics_v3_server};
use s3lite_kernel::domain::kernel::objnames::SYS_RESERVED_BUCKET_PATH;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_services::cmd::{
    AppState, AuthCtx, BatchJobSubmitterPtr, BucketEncryptionQueries, BucketMetadataStore,
    BucketObjectLockQueries, BucketPolicyQueries, BucketQuotaQueries, BucketVersioningQueries,
    LifecycleSysHandle, METRICS_CONTENT_TYPE, ReplicationStatsReports, ScrapeSource,
    metrics_authorize, metrics_bucket_handler, metrics_legacy_scrape, metrics_node_handler,
    metrics_resource_handler, metrics_server_handler,
};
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
use crate::pkg::env;
use std::sync::Arc;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use axum::extract::{Request, State};
use axum::response::{IntoResponse, Response};
use axum::routing::any;

pub(crate) const PROMETHEUS_METRICS_PATH_LEGACY: &str = "/prometheus/metrics";
pub(crate) const PROMETHEUS_METRICS_V2_CLUSTER_PATH: &str = "/v2/metrics/cluster";
pub(crate) const PROMETHEUS_METRICS_V2_BUCKET_PATH: &str = "/v2/metrics/bucket";
pub(crate) const PROMETHEUS_METRICS_V2_NODE_PATH: &str = "/v2/metrics/node";
pub(crate) const PROMETHEUS_METRICS_V2_RESOURCE_PATH: &str = "/v2/metrics/resource";

// Metrics v3 endpoints
pub(crate) const METRICS_V3_PATH: &str = "/metrics/v3";

// Standard env prometheus auth type
pub(crate) const ENV_PROMETHEUS_AUTH_TYPE: &str = "S3LITE_PROMETHEUS_AUTH_TYPE";

pub(crate) type PrometheusAuthType = String;

pub(crate) const PROMETHEUS_JWT: &str = "jwt";
pub(crate) const PROMETHEUS_PUBLIC: &str = "public";

/// What the metrics endpoints share.
struct MetricsState {
    tele: &'static TeleState,
    /// The state a scrape token is authenticated against.
    app: &'static AppState,
    /// A scrape needs a prometheus bearer token.
    auth: bool,
    v3: MetricsV3Server,
}

type Metrics = State<Arc<MetricsState>>;

impl MetricsState {
    async fn authorize(&self, rest_request: &RestReq) -> Option<Response> {
        if !self.auth {
            return None;
        }
        metrics_authorize(&AuthCtx::of(self.app), &rest_request.ctx, &rest_request.head()).await.err().map(|error| json_error(&rest_request.ctx, error, rest_request.uri.path()))
    }
}

fn exposition(body: Vec<u8>, name: &'static str) -> Response {
    let mut resp = body.into_response();
    set_header(&mut resp, "content-type", METRICS_CONTENT_TYPE);
    named(name, resp)
}

/// A v2 scrape: authorization, then the samples of the source.
async fn scrape(state: &MetricsState, req: Request, source: ScrapeSource) -> Response {
    let request = RestReq::new(req);
    if let Some(denied) = state.authorize(&request).await {
        return named("handler.MetricsAuth", denied);
    }
    match source.scrape().await {
        Ok(body) => exposition(body, source.func_name),
        Err(error) => named(source.func_name, json_error(&request.ctx, error, request.uri.path())),
    }
}

async fn legacy(State(state): Metrics, req: Request) -> Response {
    let request = RestReq::new(req);
    if let Some(denied) = state.authorize(&request).await {
        return named("handler.MetricsAuth", denied);
    }
    // The text exposition is written into memory, which does not fail.
    exposition(metrics_legacy_scrape().expect("a text exposition into memory"), "handler.MetricsLegacy")
}

async fn cluster(State(state): Metrics, req: Request) -> Response {
    let source = metrics_server_handler(state.tele);
    scrape(&state, req, source).await
}

async fn bucket(State(state): Metrics, req: Request) -> Response {
    let source = metrics_bucket_handler(state.tele);
    scrape(&state, req, source).await
}

async fn node(State(state): Metrics, req: Request) -> Response {
    let source = metrics_node_handler(state.tele);
    scrape(&state, req, source).await
}

async fn resource(State(state): Metrics, req: Request) -> Response {
    let source = metrics_resource_handler(state.tele);
    scrape(&state, req, source).await
}

async fn v3(State(state): Metrics, req: Request) -> Response {
    let request = RestReq::new(req);
    if let Some(denied) = state.authorize(&request).await {
        return named("handler.MetricsAuth", denied);
    }
    let comps = request.uri.path().strip_prefix(&format!("{SYS_RESERVED_BUCKET_PATH}{METRICS_V3_PATH}")).unwrap_or_default().to_string();
    named("handler.MetricsV3", state.v3.serve(&request, &comps))
}

/// The router of the metrics endpoints: a scrape needs a prometheus token unless the environment makes the endpoints public.
pub(crate) fn metrics_router(app: &'static AppState) -> axum::Router {
    let auth_type: PrometheusAuthType = env::get_value(ENV_PROMETHEUS_AUTH_TYPE, PROMETHEUS_JWT).to_lowercase();
    metrics_router_with(app, auth_type != PROMETHEUS_PUBLIC)
}

/// The router of the metrics endpoints; `auth` says whether a scrape needs a prometheus token.
pub(crate) fn metrics_router_with(app: &'static AppState, auth: bool) -> axum::Router {
    let state = Arc::new(MetricsState { tele: &app.tele, app, auth, v3: new_metrics_v3_server(app) });
    let path = |suffix: &str| format!("{SYS_RESERVED_BUCKET_PATH}{suffix}");
    axum::Router::new()
        .route(&path(PROMETHEUS_METRICS_PATH_LEGACY), any(legacy))
        .route(&path(PROMETHEUS_METRICS_V2_CLUSTER_PATH), any(cluster))
        .route(&path(PROMETHEUS_METRICS_V2_BUCKET_PATH), any(bucket))
        .route(&path(PROMETHEUS_METRICS_V2_NODE_PATH), any(node))
        .route(&path(PROMETHEUS_METRICS_V2_RESOURCE_PATH), any(resource))
        // It also accepts an optional query parameter `?list` - see the handler for details.
        .route(&path(METRICS_V3_PATH), any(v3))
        .route(&format!("{}/{{*rest}}", path(METRICS_V3_PATH)), any(v3))
        .with_state(state)
}
