//! The configuration calls of the admin REST API (`/api/v1/config...`) as native handlers: their routes, the errors they
//! answer without an object layer, and the helpers that parse their input.
use axum::body::Body;
use s3lite_api::cmd::rest_kit::{AdminCall, AdminErr, RestReq};
use s3lite_api::cmd::{config_body, parse_history_count, split_sub_sys_key};
use s3lite_api::cmd::api_v1::admin_routes;
use s3lite_services::cmd::{AppState, PoolDecommissionControl, TierLookup, target};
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

fn fresh() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

/// Every route of the family with a request that matches it, and the method that is not served on its path.
const ROUTES: &[(&str, &str, &str)] = &[
    ("GET", "/config", "DELETE"),
    ("PUT", "/config", "DELETE"),
    ("GET", "/config/kv?key=api", "POST"),
    ("PUT", "/config/kv", "GET"),
    ("DELETE", "/config/kv", "GET"),
    ("GET", "/config/help?subSys=api&key=", "POST"),
    ("GET", "/config/history?count=5", "POST"),
    ("GET", "/config/history", "POST"),
    ("PUT", "/config/history/abc", "GET"),
    ("DELETE", "/config/history/abc", "GET"),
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
}

#[tokio::test(flavor = "multi_thread")]
async fn routes_with_query_patterns_need_their_query() {
    let state = fresh();
    for path in ["/config/help", "/config/help?subSys=api"] {
        assert_eq!(status(state, "GET", &format!("{API_ROOT}{path}")).await, 404, "GET {path} without its query");
    }
    // the path of the kv calls is served for PUT and DELETE as well: GET without its key is the wrong method there
    assert_eq!(status(state, "GET", &format!("{API_ROOT}/config/kv")).await, 405, "GET /config/kv without its key");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_old_routes_are_gone() {
    let state = fresh();
    for (method, path) in [("GET", "/minio/admin/v3/get-config-kv?key=api"), ("PUT", "/minio/admin/v3/set-config-kv"), ("GET", "/minio/admin/v3/config")] {
        assert_eq!(status(state, method, path).await, 404, "{method} {path}");
    }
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

/// API_ROOT call as the route table would hand it to a handler.
fn call(method: &str, uri: &str, length: Option<usize>) -> AdminCall {
    let mut test_uri = http::Request::builder().method(method).uri(uri);
    if let Some(n) = length {
        test_uri = test_uri.header("content-length", n);
    }
    AdminCall::new(fresh(), "Test", RestReq::new(test_uri.body(Body::empty()).unwrap()), (s3lite_ctx::Ctx::background(), Default::default()))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_config_body_above_the_limit_is_refused_as_json() {
    let mut admin_call = call("PUT", &format!("{API_ROOT}/config/kv"), Some(300_000));
    let AdminErr(response) = config_body(&mut admin_call).await.err().expect("an error reply");
    assert_eq!(response.status().as_u16(), 400);
    let body = axum::body::to_bytes(response.into_body(), 1 << 20).await.unwrap();
    assert!(String::from_utf8_lossy(&body).starts_with("{\"error\":"));
    let mut admin_call = call("PUT", &format!("{API_ROOT}/config/kv"), Some(0));
    assert!(config_body(&mut admin_call).await.is_ok(), "an empty body passes");
}

#[test]
fn a_config_key_names_its_subsystem_and_target() {
    assert_eq!(split_sub_sys_key("api"), ("api".to_string(), String::new()), "all targets");
    assert_eq!(split_sub_sys_key("notify_webhook:1"), ("notify_webhook".to_string(), "1".to_string()));
    let (sub, target) = split_sub_sys_key("identity_openid:");
    assert_eq!((sub.as_str(), target.as_str()), ("identity_openid", s3lite_api::admin_types::DEFAULT), "the default target");
    assert_eq!(split_sub_sys_key(""), (String::new(), String::new()));
}

#[test]
fn the_history_count_defaults_to_ten() {
    assert_eq!(parse_history_count(""), Ok(10));
    assert_eq!(parse_history_count("3"), Ok(3));
    assert_eq!(parse_history_count("-1"), Ok(-1));
    assert!(parse_history_count("many").is_err());
}
