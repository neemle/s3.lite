//! /minio/health/* before the object layer exists (DOS-83): Go (cmd/healthcheck-handler.go, observed on the Go binary
//! with a start that waits for a missing peer) answers
//!   ready, live          200 with `x-minio-server-status: offline` (they only flag it, they do not fail),
//!   cluster, cluster/read 503 with `x-minio-server-status: offline`.
//! The S3 API answers 503 until the object layer is installed; the two cluster probes are the readiness signal that fails.
use axum::body::Body;
use s3lite_api::cmd::{check_health, health_check_router};
use s3lite_services::cmd::{AppState, PoolDecommissionControl, SrDepsPorts, TierLookup};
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
use tower::ServiceExt;

fn fresh() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

/// Status and `x-minio-server-status` of the answer of the health router to a request.
fn probe(method: &str, path: &str, peer: bool) -> (u16, String) {
    let mut req = http::Request::builder().method(method).uri(path);
    if peer {
        req = req.header("x-minio-from-peer", "1");
    }
    let response = s3lite_rt::block_on(health_check_router(fresh()).oneshot(req.body(Body::empty()).unwrap())).unwrap();
    let status = response.headers().get("x-minio-server-status").and_then(|headers| headers.to_str().ok()).unwrap_or_default().to_string();
    (response.status().as_u16(), status)
}

#[test]
fn no_object_layer_ready_and_live_flag_offline_but_answer_200() {
    assert!(fresh().infra.object_layer().is_none());
    for method in ["GET", "HEAD"] {
        assert_eq!(probe(method, "/minio/health/ready", false), (200, "offline".to_string()), "ready {method}");
        assert_eq!(probe(method, "/minio/health/live", false), (200, "offline".to_string()), "live {method}");
    }
}

#[test]
fn no_object_layer_cluster_probes_answer_503_offline() {
    assert!(fresh().infra.object_layer().is_none());
    assert!(check_health(&fresh().buckets, &fresh().iam, &fresh().infra).is_err());
    for path in ["/minio/health/cluster", "/minio/health/cluster/read"] {
        assert_eq!(probe("GET", path, false), (503, "offline".to_string()), "{path}");
    }
}

#[test]
fn peer_calls_are_always_ready() {
    assert_eq!(probe("GET", "/minio/health/ready", true).0, 200);
}
