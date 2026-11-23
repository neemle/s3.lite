//! The server administration API of `/api/v1` (info, storage, usage, metrics, health info, service, update, heal,
//! locks, speed tests, trace and log) as native handlers: their routes, the JSON errors they answer without an object layer,
//! the helpers that parse their input and the streamed reply the long calls share.
use axum::body::Body;
use bytes::Bytes;
use s3lite_api::cmd::rest_kit::{AdminCall, AdminErr, Frame, RestReq, StreamKind, chunk_frames, json_line, stream_reply};
use anyhow::anyhow;
use axum::http::header;
use s3lite_api::cmd::{
    AdminAPIHandlers, HealInitParams, HealResp, ObjectSpeedParams, console_log_kind, content_type,
    drive_speed_test_opts, extract_heal_init_params, extract_trace_options, failed,
    health_deadline, health_info_frames, net_perf_duration, parse_metrics_params,
    parse_top_locks_count, peer_service_result, service_action_signal, top_lock_entries,
};
use s3lite_api::cmd::api_v1::admin_routes;
use s3lite_policy::domain::policy;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_services::cmd::{
    AppState, AuthPorts, BucketMetadataRegistry, ErrorCodeMapExt, GLOBAL_NET_PERF_MIN_DURATION,
    IamStoreSlots, LockRequesterInfo, NO_ERROR, NotificationPeerErr, PeerLocks,
    PoolDecommissionControl, ServiceControlBroadcast, TierLookup, erasure,
};
use s3lite_types::prelude::Result;
use s3lite_types::reloc::api_errors::{
    APIErrorCode, ERROR_CODES, ERR_HEAL_MISSING_BUCKET, ERR_INVALID_BUCKET_NAME,
    ERR_INVALID_REQUEST, ERR_REQUEST_BODY_PARSE,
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
use s3lite_api::admin_types;
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tower::ServiceExt;

/// API_ROOT state of its own, as the heal and lock routes exist only on erasure setups.
fn fresh(erasure: bool) -> &'static AppState {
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

const API_ROOT: &str = "/api/v1";

/// Every route of the family with a request that matches it.
const ROUTES: &[(&str, &str)] = &[
    ("GET", "/info"),
    ("GET", "/storage"),
    ("GET", "/usage?capacity=true"),
    ("GET", "/metrics?n=1"),
    ("GET", "/health-info"),
    ("POST", "/service/restart"),
    ("POST", "/update?updateURL=http%3A%2F%2Fhost%2Frelease"),
    ("POST", "/heal"),
    ("POST", "/heal/bucket"),
    ("POST", "/heal/bucket/some/prefix"),
    ("GET", "/heal-status"),
    ("GET", "/locks"),
    ("DELETE", "/locks?paths=bucket%2Fobject"),
    ("POST", "/speedtest/object"),
    ("POST", "/speedtest/drive"),
    ("POST", "/speedtest/net"),
    ("POST", "/speedtest/site"),
    ("GET", "/trace"),
    ("GET", "/log"),
];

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
fn call(app: &'static AppState, method: &str, uri: &str, vars: &[(&str, &str)]) -> AdminCall {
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

fn query(pairs: &[(&str, &str)]) -> impl Fn(&str) -> String {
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

#[test]
fn metrics_query_is_read_as_given() {
    let metrics_params = parse_metrics_params(query(&[
        ("interval", "5s"), ("n", "3"), ("types", "4"), ("by-disk", "TRUE"), ("by-host", "true"),
        ("disks", "d1,,d2"), ("hosts", "h1"), ("by-jobID", "job"), ("by-depID", "dep"),
    ]));
    assert_eq!(metrics_params.interval, Duration::from_secs(5));
    assert_eq!(metrics_params.n, 3);
    assert_eq!(metrics_params.types.0, 4);
    assert!(metrics_params.by_disk && metrics_params.by_host);
    assert_eq!(metrics_params.opts.disks, ["d1", "d2"].iter().map(|item| item.to_string()).collect());
    assert_eq!(metrics_params.opts.hosts.len(), 1);
    assert_eq!((metrics_params.opts.job_id.as_str(), metrics_params.opts.dep_id.as_str()), ("job", "dep"));
}

#[test]
fn metrics_query_ignores_what_it_cannot_use() {
    let metrics_params = parse_metrics_params(query(&[("interval", "10ms"), ("n", "-4"), ("types", "x"), ("disks", ",d1")]));
    assert_eq!(metrics_params.interval, Duration::from_secs(1), "below one second");
    assert_eq!(metrics_params.n, i64::from(i32::MAX), "not positive");
    assert_eq!(metrics_params.types.0, admin_types::METRICS_ALL.0, "not a number");
    assert!(metrics_params.opts.disks.is_empty(), "a list that starts with an empty entry names nothing");
}

#[test]
fn health_deadline_is_ten_seconds_unless_asked() {
    assert_eq!(health_deadline("").unwrap(), Duration::from_secs(10));
    assert_eq!(health_deadline("30s").unwrap(), Duration::from_secs(30));
    assert!(health_deadline("junk").is_err());
}

#[test]
fn health_info_stream_writes_a_line_per_report_and_fills_with_a_space() {
    let mut frames = health_info_frames();
    let first = frames(Frame::Item(admin_types::HealthInfo::default())).unwrap();
    assert!(first.ends_with(b"\n") && first.iter().filter(|item| **item == b'\n').count() == 1, "one line");
    assert!(serde_json::from_slice::<serde_json::Value>(&first).is_ok());
    assert_eq!(frames(Frame::Idle), Some(Bytes::from_static(b" ")));
}

#[test]
fn top_locks_count() {
    assert_eq!(parse_top_locks_count("").unwrap(), 10);
    assert_eq!(parse_top_locks_count("25").unwrap(), 25);
    assert_eq!(parse_top_locks_count("0").unwrap(), 0);
    assert!(parse_top_locks_count("x").is_err() && parse_top_locks_count("-1").is_err());
}

fn lock(name: &str, uid: &str, writer: bool, quorum: i64) -> LockRequesterInfo {
    LockRequesterInfo { name: name.to_string(), uid: uid.to_string(), writer: writer, quorum: quorum, ..Default::default() }
}

fn peer_locks(address: &str, locks: Vec<LockRequesterInfo>) -> Option<PeerLocks> {
    Some(PeerLocks { addr: address.to_string(), locks: HashMap::from([("bucket/object".to_string(), locks)]) })
}

#[test]
fn top_locks_join_the_servers_of_one_lock() {
    let peers = [peer_locks("a:9000", vec![lock("bucket/object", "u1", true, 2)]), None, peer_locks("b:9000", vec![lock("bucket/object", "u1", true, 2)])];
    let entries = top_lock_entries(&peers, false);
    assert_eq!(entries.len(), 1);
    let test_entries = entries.iter().next().unwrap();
    assert_eq!((test_entries.type_.as_str(), test_entries.id.as_str(), test_entries.resource.as_str()), ("WRITE", "u1", "bucket/object"));
    assert_eq!(test_entries.server_list, ["a:9000", "b:9000"]);
}

#[test]
fn top_locks_without_quorum_are_stale() {
    let peers = [peer_locks("a:9000", vec![lock("bucket/object", "u1", false, 2)])];
    assert_eq!(top_lock_entries(&peers, false).len(), 0, "one server of two: no quorum");
    let stale = top_lock_entries(&peers, true);
    assert_eq!(stale.len(), 1);
    assert_eq!(stale.iter().next().unwrap().type_, "READ");
}

fn heal_params(uri: &str, vars: &[(&str, &str)], body: &str) -> Result<HealInitParams, APIErrorCode> {
    let req = http::Request::builder().method("POST").uri(uri).body(Body::empty()).unwrap();
    let vars: HashMap<String, String> = vars.iter().map(|(k, value)| (k.to_string(), value.to_string())).collect();
    extract_heal_init_params(&vars, &RestReq::new(req), body.as_bytes(), &s3lite_api::prelude::SysDirs::standard())
}

#[test]
fn heal_params_name_bucket_and_prefix() {
    let hip = heal_params("/heal/bucket/p/q", &[("bucket", "bucket"), ("prefix", "p/q")], "{}").unwrap();
    assert_eq!((hip.bucket.as_str(), hip.obj_prefix.as_str()), ("bucket", "p/q"));
    assert!(hip.client_token.is_empty() && !hip.force_start && !hip.force_stop);
    let all = heal_params("/heal", &[], "{\"recursive\":true}").unwrap();
    assert!(all.bucket.is_empty() && all.hs.recursive);
}

#[test]
fn heal_params_reject_a_bad_target() {
    assert_eq!(heal_params("/heal", &[("prefix", "p")], "{}").err(), Some(ERR_HEAL_MISSING_BUCKET));
    assert_eq!(heal_params("/heal/a", &[("bucket", "a")], "{}").err(), Some(ERR_INVALID_BUCKET_NAME));
}

#[test]
fn heal_params_reject_conflicting_flags() {
    assert_eq!(heal_params("/heal/b?forceStart&forceStop", &[], "{}").err(), Some(ERR_INVALID_REQUEST));
    assert_eq!(heal_params("/heal/b?clientToken=t&forceStart", &[], "{}").err(), Some(ERR_INVALID_REQUEST));
    assert_eq!(heal_params("/heal/b?clientToken=t&forceStop", &[], "{}").err(), Some(ERR_INVALID_REQUEST));
    let hip = heal_params("/heal?forceStart", &[], "{}").unwrap();
    assert!(hip.force_start && !hip.force_stop);
}

#[test]
fn heal_params_read_the_body_only_without_a_token() {
    assert_eq!(heal_params("/heal", &[], "").err(), Some(ERR_REQUEST_BODY_PARSE), "the options are required");
    assert_eq!(heal_params("/heal", &[], "{nope").err(), Some(ERR_REQUEST_BODY_PARSE));
    let hip = heal_params("/heal?clientToken=tok", &[], "{nope").unwrap();
    assert_eq!(hip.client_token, "tok", "the body is ignored when a token is given");
}

#[test]
fn heal_reply_body() {
    let ctx = Ctx::background();
    let ok = HealResp { resp_bytes: b"{\"x\":1}".to_vec(), api_err: NO_ERROR.clone(), ..Default::default() };
    assert_eq!(&ok.body(&ctx, "/heal", "")[..], b"{\"x\":1}");
    let failed = HealResp { api_err: ERROR_CODES.to_api_err(ERR_INVALID_REQUEST), err_body: "stop it".to_string(), ..Default::default() };
    let text = String::from_utf8(failed.body(&ctx, "/heal/b", "").to_vec()).unwrap();
    assert!(text.contains("InvalidRequest") && text.contains("stop it") && text.contains("/heal/b"), "{text}");
    assert_eq!(failed.error().description, "stop it");
    assert_eq!(HealResp { api_err: ERROR_CODES.to_api_err(ERR_INVALID_REQUEST), ..Default::default() }.error().description, ERROR_CODES.to_api_err(ERR_INVALID_REQUEST).description);
}

fn form(pairs: &[(&str, &str)]) -> impl Fn(&str) -> String {
    let map: HashMap<String, String> = pairs.iter().map(|(k, value)| (k.to_string(), value.to_string())).collect();
    move |key| map.get(key).cloned().unwrap_or_default()
}

#[test]
fn speed_test_parameters_have_defaults() {
    let object_speed_params = ObjectSpeedParams::parse(form(&[]));
    assert_eq!((object_speed_params.size, object_speed_params.concurrent, object_speed_params.duration), (64 << 20, 32, Duration::from_secs(10)));
    let object_speed_params = ObjectSpeedParams::parse(form(&[("size", "100"), ("concurrent", "2"), ("duration", "5s"), ("bucket", " b "), ("autotune", "true")]));
    assert_eq!((object_speed_params.size, object_speed_params.concurrent, object_speed_params.duration, object_speed_params.bucket.as_str(), object_speed_params.autotune), (100, 2, Duration::from_secs(5), "b", true));
    let test_drive_speed_test_opts = drive_speed_test_opts(form(&[("serial", "true"), ("blocksize", "x")]));
    assert!(test_drive_speed_test_opts.serial);
    assert_eq!((test_drive_speed_test_opts.block_size, test_drive_speed_test_opts.file_size), (4 << 20, 1 << 30), "not a number: default");
}

#[test]
fn net_perf_duration_is_rounded_and_has_a_floor() {
    assert_eq!(net_perf_duration("junk"), GLOBAL_NET_PERF_MIN_DURATION);
    assert_eq!(net_perf_duration("0s"), GLOBAL_NET_PERF_MIN_DURATION);
    assert_eq!(net_perf_duration("20s"), Duration::from_secs(20));
}

#[test]
fn trace_and_log_parameters() {
    let (options, res) = extract_trace_options(form(&[("s3", "true"), ("internal", "true"), ("storage", "true"), ("os", "true"), ("err", "true")]));
    assert!(res.is_ok() && options.s3 && options.internal && options.storage && options.os && options.only_errors);
    assert!(extract_trace_options(form(&[("threshold", "nonsense")])).1.is_err(), "a bad threshold is a bad request");
    assert_eq!(console_log_kind(""), admin_types::LOG_MASK_ALL);
    assert_eq!(console_log_kind("junk"), admin_types::LOG_MASK_ALL);
}

/// API_ROOT call as the route table builds it, for the helpers that need one.
fn admin_call() -> AdminCall {
    call(fresh(true), "POST", "/api/v1/speedtest/object", &[])
}

#[tokio::test(flavor = "multi_thread")]
async fn event_streams_have_the_event_headers() {
    let response = stream_reply(&admin_call(), StreamKind::Event, |_out, _ctx| async {});
    let header = |name: &str| response.headers().get(name).map(|test_header| test_header.to_str().unwrap().to_string());
    assert_eq!(header("content-type").as_deref(), Some("text/event-stream"));
    assert_eq!(header("cache-control").as_deref(), Some("no-cache"));
    assert_eq!(header("x-accel-buffering").as_deref(), Some("no"));
}

#[test]
fn json_lines_end_with_a_newline() {
    assert_eq!(json_line(&serde_json::json!([1, 2])).unwrap(), b"[1,2]\n");
    let mut frames = chunk_frames(b" ");
    assert_eq!(frames(Frame::Idle), Some(Bytes::from_static(b" ")));
}
