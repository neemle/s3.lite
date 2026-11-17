//! The server administration API of `/api/v1` (info, storage, usage, metrics, health info, service, update, heal, profiling,
//! locks, speed tests, trace and log) as native handlers: their routes, the JSON errors they answer without an object layer,
//! the helpers that parse their input and the streamed reply the long calls share.
use axum::body::Body;
use bytes::Bytes;
use s3lite_api::cmd::rest_kit::{AdminCall, AdminErr, Frame, RestReq, StreamKind, chunk_frames, json_line, pump, stream_reply};
use s3lite_api::cmd::*;
use s3lite_api::madmin;
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tower::ServiceExt;

/// A state of its own, as the heal and lock routes exist only on erasure setups.
fn fresh(erasure: bool) -> &'static AppState {
    let st: &'static AppState = Box::leak(Box::new(AppState::new()));
    st.rt.is_erasure.store(erasure, Ordering::SeqCst);
    st.rt.is_dist_erasure.store(erasure, Ordering::SeqCst);
    st
}

async fn send(router: axum::Router, method: &str, uri: &str) -> axum::response::Response {
    let req = http::Request::builder().method(method).uri(uri).body(Body::empty()).unwrap();
    router.oneshot(req).await.unwrap()
}

async fn status(app: &'static AppState, method: &str, uri: &str) -> u16 {
    send(adminRoutes(app, true), method, uri).await.status().as_u16()
}

/// The JSON of a reply and its content type.
async fn json_of(resp: axum::response::Response) -> (u16, Option<String>, serde_json::Value) {
    let code = resp.status().as_u16();
    let content_type = resp.headers().get("content-type").map(|v| v.to_str().unwrap().to_string());
    let body = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap();
    (code, content_type, serde_json::from_slice(&body).unwrap_or(serde_json::Value::Null))
}

const A: &str = "/api/v1";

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
    ("POST", "/profiling?profilerType=cpu"),
    ("GET", "/profiling"),
    ("POST", "/profile?profilerType=cpu"),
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
    ["/info", "/profil", "/trace"].iter().any(|path| uri.starts_with(path))
}

#[tokio::test(flavor = "multi_thread")]
async fn every_route_of_the_family_is_served() {
    let st = fresh(true);
    for (m, path) in ROUTES {
        let s = status(st, m, &format!("{A}{path}")).await;
        assert!(s != 404 && s != 405, "{m} {path}: {s}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn other_methods_are_not_allowed() {
    let st = fresh(true);
    for (_, path) in ROUTES {
        assert_eq!(status(st, "PATCH", &format!("{A}{path}")).await, 405, "PATCH {path}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_route_serves_exactly_the_methods_it_was_registered_for() {
    let st = fresh(true);
    for (m, path) in [("GET", "/service/restart"), ("DELETE", "/service/restart"), ("POST", "/info"), ("POST", "/storage"), ("GET", "/heal"), ("POST", "/heal-status"), ("POST", "/trace"), ("GET", "/speedtest/net"), ("PUT", "/locks"), ("DELETE", "/profiling")] {
        assert_eq!(status(st, m, &format!("{A}{path}")).await, 405, "{m} {path}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn routes_with_query_patterns_need_their_query() {
    let st = fresh(true);
    // the path has routes for other methods too, so the call that matches none of them is answered as a wrong method
    for (m, path) in [("POST", "/profiling"), ("DELETE", "/locks")] {
        let s = status(st, m, &format!("{A}{path}")).await;
        assert!(s == 404 || s == 405, "{m} {path} without its query: {s}");
    }
    assert!(status(st, "GET", &format!("{A}/profiling")).await != 404, "the download needs no query");
    assert!(status(st, "POST", &format!("{A}/update")).await != 404, "the update URL is optional");
}

#[tokio::test(flavor = "multi_thread")]
async fn heal_and_lock_routes_exist_only_on_erasure_setups() {
    let st = fresh(false);
    for (m, path) in [("POST", "/heal"), ("POST", "/heal/bucket"), ("GET", "/heal-status"), ("GET", "/locks"), ("DELETE", "/locks?paths=x")] {
        assert_eq!(status(st, m, &format!("{A}{path}")).await, 404, "{m} {path}");
    }
    assert!(status(st, "GET", &format!("{A}/storage")).await != 404);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_lock_routes_need_a_distributed_setup() {
    let st = fresh(true);
    st.rt.is_dist_erasure.store(false, Ordering::SeqCst);
    // heal is served by an erasure setup alone; the locks only by the distributed one
    assert!(status(st, "POST", &format!("{A}/heal")).await != 404);
    assert_eq!(status(st, "GET", &format!("{A}/locks")).await, 404);
}

#[tokio::test(flavor = "multi_thread")]
async fn without_object_layer_the_reply_is_the_json_not_initialized_error() {
    let st = fresh(true);
    for (m, path) in ROUTES.iter().filter(|(_, path)| !checks_credentials_first(path)) {
        let resp = send(adminRoutes(st, true), m, &format!("{A}{path}")).await;
        assert!(resp.headers().contains_key("x-amz-request-id"), "{path}: standard headers");
        let (code, content_type, body) = json_of(resp).await;
        assert_eq!(code, 503, "{m} {path}");
        assert_eq!(content_type.as_deref(), Some("application/json"), "{path}");
        assert!(body["error"].as_str().is_some_and(|e| e.contains("Server not initialized")), "{path}: {body}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn calls_without_credentials_answer_a_json_error() {
    let st = fresh(true);
    for (m, path) in ROUTES.iter().filter(|(_, path)| checks_credentials_first(path)) {
        let (code, content_type, body) = json_of(send(adminRoutes(st, true), m, &format!("{A}{path}")).await).await;
        assert!((400..500).contains(&code), "{m} {path}: {code}");
        assert_eq!(content_type.as_deref(), Some("application/json"), "{path}");
        assert!(body["error"].as_str().is_some_and(|e| !e.contains("Server not initialized")), "{path}: {body}");
    }
}

/// The routes of the madmin protocol and the aliases of the family are gone.
#[tokio::test(flavor = "multi_thread")]
async fn the_old_routes_are_gone() {
    let st = fresh(true);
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
    for (m, path) in old {
        assert_eq!(status(st, m, &format!("/minio/admin/v3{path}")).await, 404, "{m} {path}");
    }
}

/// A call as the route table would hand it to a handler.
fn call(app: &'static AppState, method: &str, uri: &str, vars: &[(&str, &str)]) -> AdminCall {
    let req = http::Request::builder().method(method).uri(uri).body(Body::empty()).unwrap();
    AdminCall {
        app,
        api: "Test",
        r: RestReq::new(req),
        ctx: Ctx::background(),
        vars: vars.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
    }
}

async fn failure(r: Result<axum::response::Response, AdminErr>) -> (u16, String) {
    let AdminErr(resp) = r.err().expect("the handler ends with an error reply");
    let status = resp.status().as_u16();
    let body = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap();
    (status, String::from_utf8_lossy(&body).into_owned())
}

#[tokio::test(flavor = "multi_thread")]
async fn unknown_service_action_is_a_malformed_request() {
    let h = adminAPIHandlers { app: fresh(false) };
    for action in ["bogus", ""] {
        let (status, body) = failure(h.ServiceV2Handler(call(h.app, "POST", &format!("{A}/service/{action}"), &[("action", action)])).await).await;
        assert_eq!(status, 400, "{action:?}");
        let json: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert!(json["error"].is_string(), "{body}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn known_service_action_checks_the_caller_first() {
    let h = adminAPIHandlers { app: fresh(false) };
    let (status, body) = failure(h.ServiceV2Handler(call(h.app, "POST", &format!("{A}/service/freeze"), &[("action", "freeze")])).await).await;
    assert_eq!(status, 503, "no object layer yet: {body}");
    assert!(!h.app.life.service_freeze.read().is_some(), "nothing was frozen");
}

#[tokio::test(flavor = "multi_thread")]
async fn handlers_that_need_the_object_layer_answer_not_initialized() {
    let h = adminAPIHandlers { app: fresh(true) };
    let u = |p: &str| format!("{A}{p}");
    let replies = [
        failure(h.HealHandler(call(h.app, "POST", &u("/heal/bucket"), &[("bucket", "bucket")])).await).await,
        failure(h.BackgroundHealStatusHandler(call(h.app, "GET", &u("/heal-status"), &[])).await).await,
        failure(h.StorageInfoHandler(call(h.app, "GET", &u("/storage"), &[])).await).await,
        failure(h.DataUsageInfoHandler(call(h.app, "GET", &u("/usage"), &[])).await).await,
        failure(h.HealthInfoHandler(call(h.app, "GET", &u("/health-info?deadline=junk"), &[])).await).await,
        failure(h.TopLocksHandler(call(h.app, "GET", &u("/locks?count=x"), &[])).await).await,
        failure(h.ForceUnlockHandler(call(h.app, "DELETE", &u("/locks?paths=a"), &[])).await).await,
        failure(h.ServerUpdateV2Handler(call(h.app, "POST", &u("/update?updateURL=x"), &[])).await).await,
    ];
    for (status, body) in replies {
        assert_eq!(status, 503, "{body}");
        assert!(body.contains("Server not initialized"), "{body}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn info_and_profiling_ask_for_credentials_without_the_object_layer() {
    let h = adminAPIHandlers { app: fresh(true) };
    let u = |p: &str| format!("{A}{p}");
    let replies = [
        failure(h.ServerInfoHandler(call(h.app, "GET", &u("/info"), &[])).await).await,
        failure(h.StartProfilingHandler(call(h.app, "POST", &u("/profiling?profilerType=cpu"), &[])).await).await,
        failure(h.DownloadProfilingHandler(call(h.app, "GET", &u("/profiling"), &[])).await).await,
        failure(h.ProfileHandler(call(h.app, "POST", &u("/profile?profilerType=cpu&duration=1s"), &[])).await).await,
    ];
    for (status, body) in replies {
        assert!((400..500).contains(&status) && status != 404, "{status} {body}");
        assert!(serde_json::from_str::<serde_json::Value>(&body).unwrap()["error"].is_string(), "{body}");
    }
}

#[test]
fn service_actions_map_to_their_signals_and_admin_actions() {
    use s3lite_api::pkg::policy;
    let (act, sig, allowed) = serviceActionSignal("restart").unwrap();
    assert!(act == madmin::ServiceActionRestart && sig == serviceRestart && allowed == policy::ServiceRestartAdminAction);
    let (_, sig, allowed) = serviceActionSignal("stop").unwrap();
    assert!(sig == serviceStop && allowed == policy::ServiceStopAdminAction);
    let (_, freeze, a) = serviceActionSignal("freeze").unwrap();
    let (_, unfreeze, b) = serviceActionSignal("unfreeze").unwrap();
    assert!(freeze == serviceFreeze && unfreeze == serviceUnFreeze, "freeze and unfreeze are two signals");
    assert!(a == policy::ServiceFreezeAdminAction && b == a, "one admin action allows both");
    assert!(serviceActionSignal("").is_none() && serviceActionSignal("reboot").is_none());
}

fn peer(err: Option<&str>) -> NotificationPeerErr {
    NotificationPeerErr { Host: s3lite_api::pkg::net::ParseHost("node1:9000").unwrap(), Err: err.map(|e| anyhow::anyhow!("{e}")) }
}

#[test]
fn peer_service_results_carry_the_error_or_the_waiting_drives() {
    let ok = peerServiceResult(&peer(None), true);
    assert!(ok.Host.contains("node1") && ok.Err.is_empty() && ok.WaitingDrives.is_empty());
    assert_eq!(peerServiceResult(&peer(Some("boom")), true).Err, "boom");
    // a restart or stop answers the drives it waits for as JSON in the error; other actions carry the text
    let waiting = peerServiceResult(&peer(Some("{}")), true);
    assert!(waiting.Err.is_empty(), "the JSON is not an error text");
    assert_eq!(peerServiceResult(&peer(Some("{}")), false).Err, "{}");
}

fn query(pairs: &[(&str, &str)]) -> impl Fn(&str) -> String {
    let m: HashMap<String, String> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    move |k| m.get(k).cloned().unwrap_or_default()
}

#[test]
fn metrics_query_defaults() {
    let p = parseMetricsParams(query(&[]));
    assert_eq!(p.interval, Duration::from_secs(1));
    assert_eq!(p.n, i64::from(i32::MAX));
    assert_eq!(p.types.0, madmin::MetricsAll.0);
    assert!(!p.byDisk && !p.byHost && p.opts.hosts.is_empty() && p.opts.disks.is_empty());
}

#[test]
fn metrics_query_is_read_as_given() {
    let p = parseMetricsParams(query(&[
        ("interval", "5s"), ("n", "3"), ("types", "4"), ("by-disk", "TRUE"), ("by-host", "true"),
        ("disks", "d1,,d2"), ("hosts", "h1"), ("by-jobID", "job"), ("by-depID", "dep"),
    ]));
    assert_eq!(p.interval, Duration::from_secs(5));
    assert_eq!(p.n, 3);
    assert_eq!(p.types.0, 4);
    assert!(p.byDisk && p.byHost);
    assert_eq!(p.opts.disks, ["d1", "d2"].iter().map(|s| s.to_string()).collect());
    assert_eq!(p.opts.hosts.len(), 1);
    assert_eq!((p.opts.jobID.as_str(), p.opts.depID.as_str()), ("job", "dep"));
}

#[test]
fn metrics_query_ignores_what_it_cannot_use() {
    let p = parseMetricsParams(query(&[("interval", "10ms"), ("n", "-4"), ("types", "x"), ("disks", ",d1")]));
    assert_eq!(p.interval, Duration::from_secs(1), "below one second");
    assert_eq!(p.n, i64::from(i32::MAX), "not positive");
    assert_eq!(p.types.0, madmin::MetricsAll.0, "not a number");
    assert!(p.opts.disks.is_empty(), "a list that starts with an empty entry names nothing");
}

#[test]
fn health_deadline_is_ten_seconds_unless_asked() {
    assert_eq!(healthDeadline("").unwrap(), Duration::from_secs(10));
    assert_eq!(healthDeadline("30s").unwrap(), Duration::from_secs(30));
    assert!(healthDeadline("junk").is_err());
}

#[test]
fn health_info_stream_pads_the_first_report_and_fills_with_a_space() {
    let mut frames = healthInfoFrames();
    let first = frames(Frame::Item(madmin::HealthInfo::default())).unwrap();
    assert!(first.len() >= 512 && first.len().is_power_of_two() && first.ends_with(b"\n"), "{}", first.len());
    assert!(serde_json::from_slice::<serde_json::Value>(&first).is_ok(), "JSON followed by spaces");
    let second = frames(Frame::Item(madmin::HealthInfo::default())).unwrap();
    assert!(second.len() <= first.len() && second.ends_with(b"\n"), "only the first report is padded");
    assert_eq!(frames(Frame::Idle), Some(Bytes::from_static(b" ")));
}

#[test]
fn top_locks_count() {
    assert_eq!(parseTopLocksCount("").unwrap(), 10);
    assert_eq!(parseTopLocksCount("25").unwrap(), 25);
    assert_eq!(parseTopLocksCount("0").unwrap(), 0);
    assert!(parseTopLocksCount("x").is_err() && parseTopLocksCount("-1").is_err());
}

fn lock(name: &str, uid: &str, writer: bool, quorum: i64) -> lockRequesterInfo {
    lockRequesterInfo { Name: name.to_string(), UID: uid.to_string(), Writer: writer, Quorum: quorum, ..Default::default() }
}

fn peer_locks(addr: &str, locks: Vec<lockRequesterInfo>) -> Option<PeerLocks> {
    Some(PeerLocks { Addr: addr.to_string(), Locks: HashMap::from([("bucket/object".to_string(), locks)]) })
}

#[test]
fn top_locks_join_the_servers_of_one_lock() {
    let peers = [peer_locks("a:9000", vec![lock("bucket/object", "u1", true, 2)]), None, peer_locks("b:9000", vec![lock("bucket/object", "u1", true, 2)])];
    let entries = topLockEntries(&peers, false);
    assert_eq!(entries.len(), 1);
    let e = entries.iter().next().unwrap();
    assert_eq!((e.Type.as_str(), e.ID.as_str(), e.Resource.as_str()), ("WRITE", "u1", "bucket/object"));
    assert_eq!(e.ServerList, ["a:9000", "b:9000"]);
}

#[test]
fn top_locks_without_quorum_are_stale() {
    let peers = [peer_locks("a:9000", vec![lock("bucket/object", "u1", false, 2)])];
    assert_eq!(topLockEntries(&peers, false).len(), 0, "one server of two: no quorum");
    let stale = topLockEntries(&peers, true);
    assert_eq!(stale.len(), 1);
    assert_eq!(stale.iter().next().unwrap().Type, "READ");
}

#[test]
fn profile_duration() {
    assert_eq!(parseProfileDuration(""), Some(Duration::from_secs(60)));
    assert_eq!(parseProfileDuration("5s"), Some(Duration::from_secs(5)));
    assert_eq!(parseProfileDuration("-5s"), Some(Duration::ZERO), "a negative duration is no time");
    assert_eq!(parseProfileDuration("soon"), None);
}

#[test]
fn profilers_are_a_comma_separated_list() {
    assert_eq!(splitProfilers("cpu,mem"), ["cpu", "mem"]);
    assert_eq!(splitProfilers("cpu"), ["cpu"]);
}

#[test]
fn profiling_zip_buffer_hands_over_what_was_written() {
    use std::io::Write;
    let mut buf = SharedBuf::default();
    buf.write_all(b"PK").unwrap();
    buf.write_all(b"zip").unwrap();
    assert_eq!(buf.take(), b"PKzip");
    assert!(buf.take().is_empty(), "taken once");
}

fn heal_params(uri: &str, vars: &[(&str, &str)], body: &str) -> Result<healInitParams, APIErrorCode> {
    let req = http::Request::builder().method("POST").uri(uri).body(Body::empty()).unwrap();
    let vars: HashMap<String, String> = vars.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    extractHealInitParams(&vars, &RestReq::new(req), body.as_bytes(), &s3lite_api::prelude::SysDirs::standard())
}

#[test]
fn heal_params_name_bucket_and_prefix() {
    let hip = heal_params("/heal/bucket/p/q", &[("bucket", "bucket"), ("prefix", "p/q")], "{}").unwrap();
    assert_eq!((hip.bucket.as_str(), hip.objPrefix.as_str()), ("bucket", "p/q"));
    assert!(hip.clientToken.is_empty() && !hip.forceStart && !hip.forceStop);
    let all = heal_params("/heal", &[], "{\"recursive\":true}").unwrap();
    assert!(all.bucket.is_empty() && all.hs.Recursive);
}

#[test]
fn heal_params_reject_a_bad_target() {
    assert_eq!(heal_params("/heal", &[("prefix", "p")], "{}").err(), Some(ErrHealMissingBucket));
    assert_eq!(heal_params("/heal/a", &[("bucket", "a")], "{}").err(), Some(ErrInvalidBucketName));
}

#[test]
fn heal_params_reject_conflicting_flags() {
    assert_eq!(heal_params("/heal/b?forceStart&forceStop", &[], "{}").err(), Some(ErrInvalidRequest));
    assert_eq!(heal_params("/heal/b?clientToken=t&forceStart", &[], "{}").err(), Some(ErrInvalidRequest));
    assert_eq!(heal_params("/heal/b?clientToken=t&forceStop", &[], "{}").err(), Some(ErrInvalidRequest));
    let hip = heal_params("/heal?forceStart", &[], "{}").unwrap();
    assert!(hip.forceStart && !hip.forceStop);
}

#[test]
fn heal_params_read_the_body_only_without_a_token() {
    assert_eq!(heal_params("/heal", &[], "").err(), Some(ErrRequestBodyParse), "the options are required");
    assert_eq!(heal_params("/heal", &[], "{nope").err(), Some(ErrRequestBodyParse));
    let hip = heal_params("/heal?clientToken=tok", &[], "{nope").unwrap();
    assert_eq!(hip.clientToken, "tok", "the body is ignored when a token is given");
}

#[test]
fn heal_reply_body() {
    let ctx = Ctx::background();
    let ok = healResp { respBytes: b"{\"x\":1}".to_vec(), apiErr: noError.clone(), ..Default::default() };
    assert_eq!(&ok.body(&ctx, "/heal")[..], b"{\"x\":1}");
    let failed = healResp { apiErr: errorCodes.ToAPIErr(ErrInvalidRequest), errBody: "stop it".to_string(), ..Default::default() };
    let text = String::from_utf8(failed.body(&ctx, "/heal/b").to_vec()).unwrap();
    assert!(text.contains("InvalidRequest") && text.contains("stop it") && text.contains("/heal/b"), "{text}");
    assert_eq!(failed.error().Description, "stop it");
    assert_eq!(healResp { apiErr: errorCodes.ToAPIErr(ErrInvalidRequest), ..Default::default() }.error().Description, errorCodes.ToAPIErr(ErrInvalidRequest).Description);
}

fn form(pairs: &[(&str, &str)]) -> impl Fn(&str) -> String {
    let map: HashMap<String, String> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    move |key| map.get(key).cloned().unwrap_or_default()
}

#[test]
fn speed_test_parameters_have_defaults() {
    let p = ObjectSpeedParams::parse(form(&[]));
    assert_eq!((p.size, p.concurrent, p.duration), (64 << 20, 32, Duration::from_secs(10)));
    let p = ObjectSpeedParams::parse(form(&[("size", "100"), ("concurrent", "2"), ("duration", "5s"), ("bucket", " b "), ("autotune", "true")]));
    assert_eq!((p.size, p.concurrent, p.duration, p.bucket.as_str(), p.autotune), (100, 2, Duration::from_secs(5), "b", true));
    let d = driveSpeedTestOpts(form(&[("serial", "true"), ("blocksize", "x")]));
    assert!(d.Serial);
    assert_eq!((d.BlockSize, d.FileSize), (4 << 20, 1 << 30), "not a number: default");
}

#[test]
fn net_perf_duration_is_rounded_and_has_a_floor() {
    assert_eq!(net_perf_duration("junk"), globalNetPerfMinDuration);
    assert_eq!(net_perf_duration("0s"), globalNetPerfMinDuration);
    assert_eq!(net_perf_duration("20s"), Duration::from_secs(20));
}

#[test]
fn trace_and_log_parameters() {
    let (opts, res) = extractTraceOptions(form(&[("all", "true"), ("err", "true")]));
    assert!(res.is_ok() && opts.S3 && opts.Internal && opts.Storage && opts.OS && opts.OnlyErrors);
    assert!(extractTraceOptions(form(&[("threshold", "nonsense")])).1.is_err(), "a bad threshold is a bad request");
    assert_eq!(consoleLogKind(""), madmin::LogMaskAll);
    assert_eq!(consoleLogKind("junk"), madmin::LogMaskAll);
}

/// A call as the route table builds it, for the helpers that need one.
fn admin_call() -> AdminCall {
    call(app(), "POST", "/api/v1/speedtest/object", &[])
}

#[tokio::test(flavor = "multi_thread")]
async fn stream_reply_streams_lines_and_ends_with_the_task() {
    let resp = stream_reply(&admin_call(), StreamKind::JsonLines, |out, _ctx| async move {
        assert!(out.send_json(&serde_json::json!({"n": 1})).await);
        assert!(out.send_json(&serde_json::json!({"n": 2})).await);
    });
    assert_eq!(resp.status().as_u16(), 200);
    assert_eq!(resp.headers().get("content-type").map(|v| v.to_str().unwrap()), Some("application/json"));
    let body = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap();
    assert_eq!(body.as_ref(), b"{\"n\":1}\n{\"n\":2}\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn event_streams_have_the_event_headers() {
    let resp = stream_reply(&admin_call(), StreamKind::Event, |_out, _ctx| async {});
    let header = |name: &str| resp.headers().get(name).map(|v| v.to_str().unwrap().to_string());
    assert_eq!(header("content-type").as_deref(), Some("text/event-stream"));
    assert_eq!(header("cache-control").as_deref(), Some("no-cache"));
    assert_eq!(header("x-accel-buffering").as_deref(), Some("no"));
}

/// When the client goes away the body is dropped: the task sees its context cancelled and its writes fail.
#[tokio::test(flavor = "multi_thread")]
async fn stream_task_ends_when_the_client_is_gone() {
    let (ended_tx, ended_rx) = tokio::sync::oneshot::channel::<bool>();
    let resp = stream_reply(&admin_call(), StreamKind::Event, |out, ctx| async move {
        let (_tx, rx) = tokio::sync::mpsc::channel::<Vec<u8>>(1);
        pump(&out, &ctx, rx, Duration::from_millis(20), chunk_frames(b" ")).await;
        let _ = ended_tx.send(ctx.is_cancelled() || out.is_closed());
    });
    let mut body = resp.into_body().into_data_stream();
    let first = futures::StreamExt::next(&mut body).await.unwrap().unwrap();
    assert_eq!(first.as_ref(), b" ", "the filler keeps the client connected");
    drop(body);
    let ended = tokio::time::timeout(Duration::from_secs(10), ended_rx).await.expect("the task ends").unwrap();
    assert!(ended);
}

#[test]
fn json_lines_end_with_a_newline() {
    assert_eq!(json_line(&serde_json::json!([1, 2])).unwrap(), b"[1,2]\n");
    let mut frames = chunk_frames(b" ");
    assert_eq!(frames(Frame::Idle), Some(Bytes::from_static(b" ")));
}
