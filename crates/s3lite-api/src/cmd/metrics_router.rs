//! The router of the metrics endpoints (`/minio/v2/metrics/...`, `/minio/prometheus/metrics`, `/minio/metrics/v3/...`).
//! The scrape needs a prometheus bearer token unless `S3LITE_PROMETHEUS_AUTH_TYPE` is `public`.
use super::rest_kit::{RestReq, json_error, named, set_header};
use super::*;
use crate::pkg::env;
use crate::prelude::*;
use axum::extract::{Request, State};
use axum::response::{IntoResponse, Response};
use axum::routing::any;

pub const prometheusMetricsPathLegacy: &str = "/prometheus/metrics";
pub const prometheusMetricsV2ClusterPath: &str = "/v2/metrics/cluster";
pub const prometheusMetricsV2BucketPath: &str = "/v2/metrics/bucket";
pub const prometheusMetricsV2NodePath: &str = "/v2/metrics/node";
pub const prometheusMetricsV2ResourcePath: &str = "/v2/metrics/resource";

// Metrics v3 endpoints
pub const metricsV3Path: &str = "/metrics/v3";

// Standard env prometheus auth type
pub const EnvPrometheusAuthType: &str = "S3LITE_PROMETHEUS_AUTH_TYPE";
pub const EnvPrometheusOpenMetrics: &str = "S3LITE_PROMETHEUS_OPEN_METRICS";

pub type prometheusAuthType = String;

pub const prometheusJWT: &str = "jwt";
pub const prometheusPublic: &str = "public";

/// What the metrics endpoints share.
struct MetricsState {
    tele: &'static TeleState,
    /// The state a scrape token is authenticated against.
    app: &'static AppState,
    /// A scrape needs a prometheus bearer token.
    auth: bool,
    v3: metricsV3Server,
}

type Metrics = State<Arc<MetricsState>>;

impl MetricsState {
    async fn authorize(&self, r: &RestReq) -> Option<Response> {
        if !self.auth {
            return None;
        }
        metricsAuthorize(&AuthCtx::of(self.app), &r.ctx, &r.head()).await.err().map(|err| json_error(&r.ctx, err, r.uri.path()))
    }
}

fn exposition(body: Vec<u8>, name: &'static str) -> Response {
    let mut resp = body.into_response();
    set_header(&mut resp, "content-type", metricsContentType);
    named(name, resp)
}

/// A v2 scrape: authorization, then the samples of the source.
async fn scrape(state: &MetricsState, req: Request, source: ScrapeSource) -> Response {
    let r = RestReq::new(req);
    if let Some(denied) = state.authorize(&r).await {
        return named("handler.MetricsAuth", denied);
    }
    match source.scrape().await {
        Ok(body) => exposition(body, source.funcName),
        Err(err) => named(source.funcName, json_error(&r.ctx, err, r.uri.path())),
    }
}

async fn legacy(State(state): Metrics, req: Request) -> Response {
    let r = RestReq::new(req);
    if let Some(denied) = state.authorize(&r).await {
        return named("handler.MetricsAuth", denied);
    }
    match metricsLegacyScrape() {
        Ok(body) => exposition(body, "handler.MetricsLegacy"),
        Err(err) => named("handler.MetricsLegacy", (::http::StatusCode::INTERNAL_SERVER_ERROR, err.to_string()).into_response()),
    }
}

async fn cluster(State(state): Metrics, req: Request) -> Response {
    let source = metricsServerHandler(state.tele);
    scrape(&state, req, source).await
}

async fn bucket(State(state): Metrics, req: Request) -> Response {
    let source = metricsBucketHandler(state.tele);
    scrape(&state, req, source).await
}

async fn node(State(state): Metrics, req: Request) -> Response {
    let source = metricsNodeHandler(state.tele);
    scrape(&state, req, source).await
}

async fn resource(State(state): Metrics, req: Request) -> Response {
    let source = metricsResourceHandler(state.tele);
    scrape(&state, req, source).await
}

async fn v3(State(state): Metrics, req: Request) -> Response {
    let r = RestReq::new(req);
    if let Some(denied) = state.authorize(&r).await {
        return named("handler.MetricsAuth", denied);
    }
    let comps = r.uri.path().strip_prefix(&format!("{sysReservedBucketPath}{metricsV3Path}")).unwrap_or_default().to_string();
    named("handler.MetricsV3", state.v3.serve(&r, &comps))
}

/// The router of the metrics endpoints.
pub fn metricsRouter(app: &'static AppState) -> axum::Router {
    let authType: prometheusAuthType = env::Get(EnvPrometheusAuthType, prometheusJWT).to_lowercase();
    let state = Arc::new(MetricsState { tele: &app.tele, app, auth: authType != prometheusPublic, v3: newMetricsV3Server(app) });
    let path = |p: &str| format!("{sysReservedBucketPath}{p}");
    axum::Router::new()
        .route(&path(prometheusMetricsPathLegacy), any(legacy))
        .route(&path(prometheusMetricsV2ClusterPath), any(cluster))
        .route(&path(prometheusMetricsV2BucketPath), any(bucket))
        .route(&path(prometheusMetricsV2NodePath), any(node))
        .route(&path(prometheusMetricsV2ResourcePath), any(resource))
        // It also accepts an optional query parameter `?list` - see the handler for details.
        .route(&path(metricsV3Path), any(v3))
        .route(&format!("{}/{{*rest}}", path(metricsV3Path)), any(v3))
        .with_state(state)
}
