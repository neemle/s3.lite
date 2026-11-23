//! The pool, rebalance, tier and batch job calls of the admin REST API (`/api/v1/pools`, `/rebalance`, `/tiers`,
//! `/tier-stats`, `/batch/jobs`) as native handlers: their routes, the errors they answer without an object layer, and the
//! helpers that parse their input.
use axum::body::Body;
use s3lite_api::cmd::{batch_request_of_id, fill_snowball_defaults, parse_batch_job};
use s3lite_api::cmd::api_v1::admin_routes;
use s3lite_services::cmd::{AppState, BatchJobReplicateV1, IamStoreSlots, PoolDecommissionControl, TierLookup, erasure};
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

const API_ROOT: &str = "/api/v1";

async fn send(app: &'static AppState, method: &str, uri: &str) -> axum::response::Response {
    let req = http::Request::builder().method(method).uri(uri).body(Body::empty()).unwrap();
    admin_routes(app).oneshot(req).await.unwrap()
}

async fn status(app: &'static AppState, method: &str, uri: &str) -> u16 {
    send(app, method, uri).await.status().as_u16()
}

/// API_ROOT state of its own; the pool and rebalance routes exist on erasure setups only.
fn fresh(erasure: bool) -> &'static AppState {
    let state: &'static AppState = Box::leak(Box::new(AppState::new()));
    state.cells.rt.is_erasure.store(erasure, std::sync::atomic::Ordering::SeqCst);
    state
}

/// The pool and rebalance routes with a request that matches them, and the method that is not served on the path.
const POOLS: &[(&str, &str, &str)] = &[
    ("GET", "/pools", "DELETE"),
    ("GET", "/pools/pool1", "DELETE"),
    ("GET", "/pools/0?by-id=true", "DELETE"),
    ("POST", "/pools/pool1/decommission", "GET"),
    ("DELETE", "/pools/pool1/decommission", "GET"),
    ("POST", "/rebalance", "PUT"),
    ("GET", "/rebalance", "PUT"),
    ("DELETE", "/rebalance", "PUT"),
];

/// The tier and batch job routes, the same way.
const OTHERS: &[(&str, &str, &str)] = &[
    ("GET", "/tiers", "DELETE"),
    ("PUT", "/tiers", "DELETE"),
    ("POST", "/tiers/WARM", "GET"),
    ("DELETE", "/tiers/WARM?force=true", "GET"),
    ("GET", "/tiers/WARM/verify", "POST"),
    ("GET", "/tier-stats", "POST"),
    ("POST", "/batch/jobs", "DELETE"),
    ("GET", "/batch/jobs?jobType=replicate", "DELETE"),
    ("GET", "/batch/jobs/replicate-1", "PUT"),
    ("GET", "/batch/jobs/replicate-1/status", "POST"),
    ("DELETE", "/batch/jobs/replicate-1", "PUT"),
];

fn all() -> Vec<(&'static str, String, &'static str)> {
    POOLS.iter().chain(OTHERS).map(|(pool, path, other)| (*pool, format!("{API_ROOT}{path}"), *other)).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn every_route_of_the_family_is_served_for_its_method_only() {
    let state = fresh(true);
    for (method, uri, other) in all() {
        let served = status(state, method, &uri).await;
        assert!(served != 404 && served != 405, "{method} {uri}: {served}");
        assert_eq!(status(state, other, &uri).await, 405, "{other} {uri}: known path, other method");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn pools_and_rebalance_exist_only_on_erasure_setups() {
    let state = fresh(false);
    for (method, path, _) in POOLS {
        assert_eq!(status(state, method, &format!("{API_ROOT}{path}")).await, 404, "{method} {path}");
    }
    for (method, path, _) in OTHERS {
        assert!(status(state, method, &format!("{API_ROOT}{path}")).await != 404, "{method} {path}: served on every setup");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_old_routes_are_gone() {
    let state = fresh(true);
    for (method, path) in [
        ("GET", "/minio/admin/v3/pools/list"),
        ("POST", "/minio/admin/v3/pools/decommission?pool=p"),
        ("POST", "/minio/admin/v3/rebalance/start"),
        ("GET", "/minio/admin/v3/tier"),
        ("GET", "/minio/admin/v3/tier-stats"),
        ("GET", "/minio/admin/v3/list-jobs"),
        ("POST", "/minio/admin/v3/start-job"),
    ] {
        assert_eq!(status(state, method, path).await, 404, "{method} {path}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn without_object_layer_the_reply_is_the_json_not_initialized_error() {
    let state = fresh(true);
    for (method, uri, _) in all() {
        let response = send(state, method, &uri).await;
        assert_eq!(response.status().as_u16(), 503, "{method} {uri}");
        assert_eq!(response.headers().get("content-type").map(|value| value.to_str().unwrap()), Some("application/json"), "{uri}");
        assert!(response.headers().contains_key("x-amz-request-id"), "{uri}: standard headers");
        let body = axum::body::to_bytes(response.into_body(), 1 << 20).await.unwrap();
        let body = String::from_utf8_lossy(&body);
        assert!(body.starts_with("{\"error\":") && body.contains("Server not initialized"), "{uri}: {body}");
    }
}

#[test]
fn a_job_id_names_the_section_of_its_job() {
    let request = batch_request_of_id("replicate-0123").unwrap();
    assert!(request.id == "replicate-0123" && request.replicate.is_some() && request.key_rotate.is_none() && request.expire.is_none());
    assert!(batch_request_of_id("keyrotate-1").unwrap().key_rotate.is_some());
    assert!(batch_request_of_id("expire-1").unwrap().expire.is_some());
    assert!(batch_request_of_id("bogus-1").is_err(), "unknown type prefix");
    let plain = batch_request_of_id("nodash").unwrap();
    assert!(plain.replicate.is_none() && plain.key_rotate.is_none() && plain.expire.is_none());
}

#[test]
fn replicate_jobs_get_the_snowball_defaults_unless_set() {
    let mut rep = BatchJobReplicateV1::default();
    rep.source.snowball.batch = Some(7);
    fill_snowball_defaults(&mut rep);
    let snowball = &rep.source.snowball;
    assert_eq!((snowball.disable, snowball.batch, snowball.in_memory, snowball.compress, snowball.skip_errs), (Some(false), Some(7), Some(true), Some(false), Some(true)));
    assert_eq!(snowball.smaller_than.as_deref(), Some("5MiB"));
}

#[test]
fn a_job_definition_needs_exactly_one_section() {
    for bad in ["{}", "replicate: {}\nexpire: {}\n", ":: [", "- 1\n- 2\n"] {
        let error = parse_batch_job(bad.as_bytes()).err().unwrap_or_else(|| panic!("{bad:?} must not parse"));
        assert!(error.http_status_code >= 400, "{bad:?}: {}", error.http_status_code);
    }
}
