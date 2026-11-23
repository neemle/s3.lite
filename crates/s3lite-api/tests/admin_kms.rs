//! The KMS calls of the admin REST API (`/api/v1/kms/...`) as native handlers: their routes, the errors they answer without
//! an object layer, and that the old surface and the admin copies are gone.
use axum::body::Body;
use s3lite_api::cmd::rest_kit::{AdminCall, AdminErr, RestReq};
use s3lite_api::cmd::{KmsAPIHandlers, management_surfaces};
use s3lite_api::cmd::api_v1::admin_routes;
use s3lite_services::cmd::{AppState, PoolDecommissionControl, TierLookup};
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

const API_ROOT: &str = "/api/v1/kms";

async fn send(app: &'static AppState, method: &str, uri: &str) -> axum::response::Response {
    let req = http::Request::builder().method(method).uri(uri).body(Body::empty()).unwrap();
    admin_routes(app).oneshot(req).await.unwrap()
}

async fn status(app: &'static AppState, method: &str, uri: &str) -> u16 {
    send(app, method, uri).await.status().as_u16()
}

fn fresh() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

/// Every route of the family with a request that matches it, and the method that is not served on its path.
const ROUTES: &[(&str, &str, &str)] = &[
    ("GET", "/status", "POST"),
    ("GET", "/metrics", "POST"),
    ("GET", "/apis", "POST"),
    ("GET", "/version", "POST"),
    ("GET", "/keys", "DELETE"),
    ("GET", "/keys?pattern=my-*", "DELETE"),
    ("POST", "/keys/my-key", "DELETE"),
    ("GET", "/keys/my-key/status", "POST"),
];

#[tokio::test(flavor = "multi_thread")]
async fn every_route_of_the_family_is_served_for_its_method_only() {
    let state = fresh();
    for (method, path, other) in ROUTES {
        let uri = format!("{API_ROOT}{path}");
        let served = status(state, method, &uri).await;
        assert!(served != 404 && served != 405, "{method} {uri}: {served}");
        assert_eq!(status(state, other, &uri).await, 405, "{other} {uri}: known path, other method");
    }
    assert_eq!(status(state, "GET", &format!("{API_ROOT}/none")).await, 404, "unknown path");
    assert_eq!(status(state, "POST", &format!("{API_ROOT}/keys")).await, 405, "creating a key needs its name in the path");
}

#[tokio::test(flavor = "multi_thread")]
async fn without_object_layer_the_reply_is_the_json_not_initialized_error() {
    let state = fresh();
    for (method, path, _) in ROUTES {
        let uri = format!("{API_ROOT}{path}");
        let response = send(state, method, &uri).await;
        assert_eq!(response.status().as_u16(), 503, "{method} {uri}");
        assert_eq!(response.headers().get("content-type").map(|value| value.to_str().unwrap()), Some("application/json"), "{uri}");
        assert!(response.headers().contains_key("x-amz-request-id"), "{uri}: standard headers");
        let body = axum::body::to_bytes(response.into_body(), 1 << 20).await.unwrap();
        let body = String::from_utf8_lossy(&body);
        assert!(body.starts_with("{\"error\":") && body.contains("Server not initialized"), "{uri}: {body}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_old_kms_routes_are_gone() {
    let state = fresh();
    for (method, path) in [
        ("GET", "/minio/kms/v1/status"),
        ("GET", "/minio/kms/v1/version"),
        ("POST", "/minio/kms/v1/key/create?key-id=k"),
        ("POST", "/minio/admin/v3/kms/status"),
        ("POST", "/minio/admin/v3/kms/key/create?key-id=k"),
        ("GET", "/minio/admin/v3/kms/key/status"),
    ] {
        assert_eq!(status(state, method, path).await, 404, "{method} {path}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_admin_surface_is_a_management_surface() {
    assert_eq!(management_surfaces(fresh()).len(), 1, "the KMS calls live under /api/v1/");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_handler_called_directly_answers_the_same_error() {
    let kms_api_handlers = KmsAPIHandlers::of(fresh());
    let req = http::Request::builder().method("GET").uri(format!("{API_ROOT}/version")).body(Body::empty()).unwrap();
    let admin_call = AdminCall::new(kms_api_handlers.app, "Test", RestReq::new(req), (s3lite_ctx::Ctx::background(), Default::default()));
    let AdminErr(response) = kms_api_handlers.kms_version_handler(admin_call).await.err().expect("an error reply");
    assert_eq!(response.status().as_u16(), 503);
    let body = axum::body::to_bytes(response.into_body(), 1 << 20).await.unwrap();
    assert!(String::from_utf8_lossy(&body).contains("Server not initialized"));
}
