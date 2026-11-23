use s3lite_api::cmd::*;
use axum::body::Body;
use bytes::Bytes;
use s3lite_api::cmd::rest_kit::{AdminCall, AdminErr, Frame, RestReq, StreamKind, chunk_frames, json_line, stream_reply};
use s3lite_api::admin_types;
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tower::ServiceExt;
use crate::heal_params::admin_call;
use crate::constants::{API_ROOT, ROUTES};

/// API_ROOT state of its own, as the heal and lock routes exist only on erasure setups.
pub(super) fn fresh(erasure: bool) -> &'static AppState {
    let state: &'static AppState = Box::leak(Box::new(AppState::new()));
    state.cells.rt.is_erasure.store(erasure, Ordering::SeqCst);
    state.cells.rt.is_dist_erasure.store(erasure, Ordering::SeqCst);
    state
}

async fn send(router: axum::Router, method: &str, uri: &str) -> axum::response::Response {
    let req = http::Request::builder().method(method).uri(uri).body(Body::empty()).unwrap();
    router.oneshot(req).await.unwrap()
}

async fn status(app: &'static AppState, method: &str, uri: &str) -> u16 {
    send(admin_routes(app), method, uri).await.status().as_u16()
}

/// The JSON of a reply and its content type.
async fn json_of(resp: axum::response::Response) -> (u16, Option<String>, serde_json::Value) {
    let code = resp.status().as_u16();
    let content_type = resp.headers().get("content-type").map(|header| header.to_str().unwrap().to_string());
    let body = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap();
    (code, content_type, serde_json::from_slice(&body).unwrap_or(serde_json::Value::Null))
}

/// The routes whose handler asks for the credentials without the object layer: an unsigned call is answered by the
/// authentication.
fn checks_credentials_first(uri: &str) -> bool {
    ["/info", "/trace"].iter().any(|path| uri.starts_with(path))
}

#[tokio::test(flavor = "multi_thread")]
async fn every_route_of_the_family_is_served() {
    let state = fresh(true);
    for (message, path) in ROUTES {
        let test_status = status(state, message, &format!("{API_ROOT}{path}")).await;
        assert!(test_status != 404 && test_status != 405, "{message} {path}: {test_status}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn other_methods_are_not_allowed() {
    let state = fresh(true);
    for (_, path) in ROUTES {
        assert_eq!(status(state, "PATCH", &format!("{API_ROOT}{path}")).await, 405, "PATCH {path}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_route_serves_exactly_the_methods_it_was_registered_for() {
    let state = fresh(true);
    for (message, path) in [("GET", "/service/restart"), ("DELETE", "/service/restart"), ("POST", "/info"), ("POST", "/storage"), ("GET", "/heal"), ("POST", "/heal-status"), ("POST", "/trace"), ("GET", "/speedtest/net"), ("PUT", "/locks")] {
        assert_eq!(status(state, message, &format!("{API_ROOT}{path}")).await, 405, "{message} {path}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn routes_with_query_patterns_need_their_query() {
    let state = fresh(true);
    // the path has routes for other methods too, so the call that matches none of them is answered as a wrong method
    for (message, path) in [("DELETE", "/locks")] {
        let test_status = status(state, message, &format!("{API_ROOT}{path}")).await;
        assert!(test_status == 404 || test_status == 405, "{message} {path} without its query: {test_status}");
    }
    assert!(status(state, "POST", &format!("{API_ROOT}/update")).await != 404, "the update URL is optional");
}

#[tokio::test(flavor = "multi_thread")]
async fn heal_and_lock_routes_exist_only_on_erasure_setups() {
    let state = fresh(false);
    for (message, path) in [("POST", "/heal"), ("POST", "/heal/bucket"), ("GET", "/heal-status"), ("GET", "/locks"), ("DELETE", "/locks?paths=x")] {
        assert_eq!(status(state, message, &format!("{API_ROOT}{path}")).await, 404, "{message} {path}");
    }
    assert!(status(state, "GET", &format!("{API_ROOT}/storage")).await != 404);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_lock_routes_need_a_distributed_setup() {
    let state = fresh(true);
    state.cells.rt.is_dist_erasure.store(false, Ordering::SeqCst);
    // heal is served by an erasure setup alone; the locks only by the distributed one
    assert!(status(state, "POST", &format!("{API_ROOT}/heal")).await != 404);
    assert_eq!(status(state, "GET", &format!("{API_ROOT}/locks")).await, 404);
}

#[tokio::test(flavor = "multi_thread")]
async fn without_object_layer_the_reply_is_the_json_not_initialized_error() {
    let state = fresh(true);
    for (message, path) in ROUTES.iter().filter(|(_, path)| !checks_credentials_first(path)) {
        let response = send(admin_routes(state), message, &format!("{API_ROOT}{path}")).await;
        assert!(response.headers().contains_key("x-amz-request-id"), "{path}: standard headers");
        let (code, content_type, body) = json_of(response).await;
        assert_eq!(code, 503, "{message} {path}");
        assert_eq!(content_type.as_deref(), Some("application/json"), "{path}");
        assert!(body["error"].as_str().is_some_and(|entry| entry.contains("Server not initialized")), "{path}: {body}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn calls_without_credentials_answer_a_json_error() {
    let state = fresh(true);
    for (message, path) in ROUTES.iter().filter(|(_, path)| checks_credentials_first(path)) {
        let (code, content_type, body) = json_of(send(admin_routes(state), message, &format!("{API_ROOT}{path}")).await).await;
        assert!((400..500).contains(&code), "{message} {path}: {code}");
        assert_eq!(content_type.as_deref(), Some("application/json"), "{path}");
        assert!(body["error"].as_str().is_some_and(|entry| !entry.contains("Server not initialized")), "{path}: {body}");
    }
}

/// The routes of the admin_types protocol and the aliases of the family are gone.
#[tokio::test(flavor = "multi_thread")]
async fn the_old_routes_are_gone() {
    let state = fresh(true);
    let old = [
        ("GET", "/info"), ("GET", "/storageinfo"), ("GET", "/datausageinfo"), ("GET", "/metrics"), ("GET", "/healthinfo"),
        ("GET", "/obdinfo"), ("POST", "/service?action=restart&type=2"), ("POST", "/service?action=restart"),
        ("POST", "/update?updateURL=x&type=2"), ("POST", "/update?updateURL=x"), ("GET", "/inspect-data"),
        ("GET", "/multipart-preflight"), ("POST", "/heal/"), ("POST", "/heal/bucket"), ("POST", "/background-heal/status"),
        ("POST", "/profiling/start?profilerType=cpu"), ("GET", "/profiling/download"), ("POST", "/profile?profilerType=cpu"),
        ("GET", "/top/locks"), ("POST", "/force-unlock?paths=x"), ("POST", "/speedtest"), ("POST", "/speedtest/object"),
        ("POST", "/speedtest/drive"), ("POST", "/speedtest/net"), ("POST", "/speedtest/site"),
        ("POST", "/speedtest/client/devnull"), ("POST", "/speedtest/client/devnull/extratime"), ("GET", "/trace"), ("GET", "/log"),
        ("POST", "/kms/status"), ("POST", "/kms/key/create?key-id=k"), ("GET", "/kms/key/status"),
    ];
    for (message, path) in old {
        assert_eq!(status(state, message, &format!("/minio/admin/v3{path}")).await, 404, "{message} {path}");
    }
}

/// API_ROOT call as the route table would hand it to a handler.
pub(super) fn call(app: &'static AppState, method: &str, uri: &str, vars: &[(&str, &str)]) -> AdminCall {
    let req = http::Request::builder().method(method).uri(uri).body(Body::empty()).unwrap();
    AdminCall::new(app, "Test", RestReq::new(req), (Ctx::background(), vars.iter().map(|(k, admin_call)| (k.to_string(), admin_call.to_string())).collect()))
}

async fn failure(value: Result<axum::response::Response, AdminErr>) -> (u16, String) {
    let AdminErr(resp) = value.err().expect("the handler ends with an error reply");
    let status = resp.status().as_u16();
    let body = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap();
    (status, String::from_utf8_lossy(&body).into_owned())
}

#[tokio::test(flavor = "multi_thread")]
async fn unknown_service_action_is_a_malformed_request() {
    let admin_api_handlers = AdminAPIHandlers::of(fresh(false));
    for action in ["bogus", ""] {
        let (status, body) = failure(admin_api_handlers.service_v2_handler(call(admin_api_handlers.app, "POST", &format!("{API_ROOT}/service/{action}"), &[("action", action)])).await).await;
        assert_eq!(status, 400, "{action:?}");
        let json: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert!(json["error"].is_string(), "{body}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn known_service_action_checks_the_caller_first() {
    let admin_api_handlers = AdminAPIHandlers::of(fresh(false));
    let (status, body) = failure(admin_api_handlers.service_v2_handler(call(admin_api_handlers.app, "POST", &format!("{API_ROOT}/service/freeze"), &[("action", "freeze")])).await).await;
    assert_eq!(status, 503, "no object layer yet: {body}");
    assert!(!admin_api_handlers.app.life.service_freeze.read().is_some(), "nothing was frozen");
}

#[tokio::test(flavor = "multi_thread")]
async fn handlers_that_need_the_object_layer_answer_not_initialized() {
    let admin_api_handlers = AdminAPIHandlers::of(fresh(true));
    let value = |text: &str| format!("{API_ROOT}{text}");
    let replies = [
        failure(admin_api_handlers.heal_handler(call(admin_api_handlers.app, "POST", &value("/heal/bucket"), &[("bucket", "bucket")])).await).await,
        failure(admin_api_handlers.background_heal_status_handler(call(admin_api_handlers.app, "GET", &value("/heal-status"), &[])).await).await,
        failure(admin_api_handlers.storage_info_handler(call(admin_api_handlers.app, "GET", &value("/storage"), &[])).await).await,
        failure(admin_api_handlers.data_usage_info_handler(call(admin_api_handlers.app, "GET", &value("/usage"), &[])).await).await,
        failure(admin_api_handlers.health_info_handler(call(admin_api_handlers.app, "GET", &value("/health-info?deadline=junk"), &[])).await).await,
        failure(admin_api_handlers.top_locks_handler(call(admin_api_handlers.app, "GET", &value("/locks?count=x"), &[])).await).await,
        failure(admin_api_handlers.force_unlock_handler(call(admin_api_handlers.app, "DELETE", &value("/locks?paths=a"), &[])).await).await,
        failure(admin_api_handlers.server_update_v2_handler(call(admin_api_handlers.app, "POST", &value("/update?updateURL=x"), &[])).await).await,
    ];
    for (status, body) in replies {
        assert_eq!(status, 503, "{body}");
        assert!(body.contains("Server not initialized"), "{body}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn info_asks_for_credentials_without_the_object_layer() {
    let admin_api_handlers = AdminAPIHandlers::of(fresh(true));
    let value = |text: &str| format!("{API_ROOT}{text}");
    let replies = [
        failure(admin_api_handlers.server_info_handler(call(admin_api_handlers.app, "GET", &value("/info"), &[])).await).await,
    ];
    for (status, body) in replies {
        assert!((400..500).contains(&status) && status != 404, "{status} {body}");
        assert!(serde_json::from_str::<serde_json::Value>(&body).unwrap()["error"].is_string(), "{body}");
    }
}

#[test]
fn service_actions_map_to_their_signals_and_admin_actions() {
    use s3lite_api::pkg::policy;
    let (act, signal, allowed) = service_action_signal("restart").unwrap();
    assert!(act == admin_types::SERVICE_ACTION_RESTART && signal == ServiceRestart && allowed == policy::SERVICE_RESTART_ADMIN_ACTION);
    let (_, signal, allowed) = service_action_signal("stop").unwrap();
    assert!(signal == ServiceStop && allowed == policy::SERVICE_STOP_ADMIN_ACTION);
    let (_, freeze, first) = service_action_signal("freeze").unwrap();
    let (_, unfreeze, second) = service_action_signal("unfreeze").unwrap();
    assert!(freeze == ServiceFreeze && unfreeze == ServiceUnFreeze, "freeze and unfreeze are two signals");
    assert!(first == policy::SERVICE_FREEZE_ADMIN_ACTION && second == first, "one admin action allows both");
    assert!(service_action_signal("").is_none() && service_action_signal("reboot").is_none());
}

fn peer(error: Option<&str>) -> NotificationPeerErr {
    NotificationPeerErr { host: s3lite_api::pkg::net::parse_host("node1:9000").unwrap(), err: error.map(|notification_peer_err| anyhow::anyhow!("{notification_peer_err}")) }
}

#[test]
fn peer_service_results_carry_the_error_or_the_waiting_drives() {
    let ok = peer_service_result(&peer(None), true);
    assert!(ok.host.contains("node1") && ok.err.is_empty() && ok.waiting_drives.is_empty());
    assert_eq!(peer_service_result(&peer(Some("boom")), true).err, "boom");
    // a restart or stop answers the drives it waits for as JSON in the error; other actions carry the text
    let waiting = peer_service_result(&peer(Some("{}")), true);
    assert!(waiting.err.is_empty(), "the JSON is not an error text");
    assert_eq!(peer_service_result(&peer(Some("{}")), false).err, "{}");
}

pub(super) fn query(pairs: &[(&str, &str)]) -> impl Fn(&str) -> String {
    let test_pairs: HashMap<String, String> = pairs.iter().map(|(k, value)| (k.to_string(), value.to_string())).collect();
    move |k| test_pairs.get(k).cloned().unwrap_or_default()
}

#[test]
fn metrics_query_defaults() {
    let metrics_params = parse_metrics_params(query(&[]));
    assert_eq!(metrics_params.interval, Duration::from_secs(1));
    assert_eq!(metrics_params.n, i64::from(i32::MAX));
    assert_eq!(metrics_params.types.0, admin_types::METRICS_ALL.0);
    assert!(!metrics_params.by_disk && !metrics_params.by_host && metrics_params.opts.hosts.is_empty() && metrics_params.opts.disks.is_empty());
}
