//! The server administration calls (service, update, storage info, data usage, metrics, locks, profiling, heal) as native
//! handlers: their routes, the errors they answer without an object layer, and the helpers that parse their input.
use axum::body::Body;
use s3lite_api::cmd::rest_kit::{AdminCall, AdminErr, RestReq};
use s3lite_api::cmd::*;
use s3lite_api::madmin;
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

const A: &str = "/minio/admin/v3";

/// Every route of the family with a request that matches it.
fn routes() -> Vec<(&'static str, String)> {
    let mut v = vec![
        ("POST", "/service?action=restart"),
        ("POST", "/service?action=stop&type=2"),
        ("POST", "/update?updateURL=http%3A%2F%2Fhost%2Frelease"),
        ("POST", "/update?updateURL=http%3A%2F%2Fhost%2Frelease&type=2"),
        ("GET", "/storageinfo"),
        ("GET", "/datausageinfo?capacity=true"),
        ("GET", "/metrics?n=1"),
        ("POST", "/heal/"),
        ("POST", "/heal/bucket"),
        ("POST", "/heal/bucket/some/prefix"),
        ("GET", "/top/locks"),
        ("POST", "/force-unlock?paths=bucket%2Fobject"),
        ("POST", "/profiling/start?profilerType=cpu"),
        ("GET", "/profiling/download"),
        ("POST", "/profile?profilerType=cpu"),
    ];
    v.sort();
    v.into_iter().map(|(m, p)| (m, format!("{A}{p}"))).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn every_route_of_the_family_is_served() {
    let st = fresh(true);
    for (m, uri) in routes() {
        let s = status(st, m, &uri).await;
        assert!(s != 404 && s != 405, "{m} {uri}: {s}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn other_methods_are_not_allowed() {
    let st = fresh(true);
    for (m, uri) in routes() {
        let other = if m == "GET" { "DELETE" } else { "GET" };
        assert_eq!(status(st, other, &uri).await, 405, "{other} {uri}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn routes_with_query_patterns_need_their_query() {
    let st = fresh(true);
    for (m, path) in [("POST", "/service"), ("POST", "/update"), ("POST", "/force-unlock"), ("POST", "/profiling/start")] {
        assert_eq!(status(st, m, &format!("{A}{path}")).await, 404, "{m} {path} without its query");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn heal_and_lock_routes_exist_only_on_erasure_setups() {
    let st = fresh(false);
    for (m, path) in [("POST", "/heal/"), ("POST", "/heal/bucket"), ("GET", "/top/locks"), ("POST", "/force-unlock?paths=x")] {
        assert_eq!(status(st, m, &format!("{A}{path}")).await, 404, "{m} {path}");
    }
    assert!(status(st, "GET", &format!("{A}/storageinfo")).await != 404);
}

#[tokio::test(flavor = "multi_thread")]
async fn without_object_layer_the_reply_is_the_json_not_initialized_error() {
    let st = fresh(true);
    // the profiling calls do not need the object layer: they ask for credentials first
    let needs_layer = |uri: &str| !uri.contains("/profil");
    for (m, uri) in routes().into_iter().filter(|(_, uri)| needs_layer(uri)) {
        let resp = send(adminRoutes(st, true), m, &uri).await;
        assert_eq!(resp.status().as_u16(), 503, "{m} {uri}");
        assert_eq!(resp.headers().get("content-type").map(|v| v.to_str().unwrap()), Some("application/json"), "{uri}");
        assert!(resp.headers().contains_key("x-amz-request-id"), "{uri}: standard headers");
        let body = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap();
        assert!(String::from_utf8_lossy(&body).contains("XMinioServerNotInitialized"), "{uri}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn profiling_calls_without_credentials_answer_a_json_error() {
    let st = fresh(true);
    for (m, path) in [("POST", "/profiling/start?profilerType=cpu"), ("GET", "/profiling/download"), ("POST", "/profile?profilerType=cpu")] {
        let resp = send(adminRoutes(st, true), m, &format!("{A}{path}")).await;
        let s = resp.status().as_u16();
        assert!((400..500).contains(&s), "{path}: {s}");
        assert_eq!(resp.headers().get("content-type").map(|v| v.to_str().unwrap()), Some("application/json"), "{path}");
    }
}

/// A call as the route table would hand it to a handler.
fn call(app: &'static AppState, method: &str, uri: &str, vars: &[(&str, &str)]) -> AdminCall {
    let req = http::Request::builder().method(method).uri(uri).body(Body::empty()).unwrap();
    AdminCall {
        app,
        api: "Test",
        r: RestReq::new(req),
        ctx: s3lite_ctx::Ctx::background(),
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
    let (status, body) = failure(h.ServiceHandler(call(h.app, "POST", &format!("{A}/service?action=bogus"), &[("action", "bogus")])).await).await;
    assert_eq!(status, 400);
    assert!(body.contains("MalformedPOSTRequest"), "{body}");
    let (status, body) = failure(h.ServiceV2Handler(call(h.app, "POST", &format!("{A}/service?action=&type=2"), &[("action", "")])).await).await;
    assert_eq!(status, 400);
    assert!(body.contains("MalformedPOSTRequest"), "{body}");
}

#[tokio::test(flavor = "multi_thread")]
async fn known_service_action_checks_the_caller_first() {
    let h = adminAPIHandlers { app: fresh(false) };
    let (status, body) = failure(h.ServiceHandler(call(h.app, "POST", &format!("{A}/service?action=freeze"), &[("action", "freeze")])).await).await;
    assert_eq!(status, 503, "no object layer yet: {body}");
    assert!(!h.app.life.service_freeze.read().is_some(), "nothing was frozen");
}

#[tokio::test(flavor = "multi_thread")]
async fn handlers_that_need_the_object_layer_answer_not_initialized() {
    let h = adminAPIHandlers { app: fresh(true) };
    let u = |p: &str| format!("{A}{p}");
    let replies = [
        failure(h.HealHandler(call(h.app, "POST", &u("/heal/bucket"), &[("bucket", "bucket")])).await).await,
        failure(h.StorageInfoHandler(call(h.app, "GET", &u("/storageinfo"), &[])).await).await,
        failure(h.DataUsageInfoHandler(call(h.app, "GET", &u("/datausageinfo"), &[])).await).await,
        failure(h.TopLocksHandler(call(h.app, "GET", &u("/top/locks?count=x"), &[])).await).await,
        failure(h.ForceUnlockHandler(call(h.app, "POST", &u("/force-unlock?paths=a"), &[("paths", "a")])).await).await,
        failure(h.ServerUpdateHandler(call(h.app, "POST", &u("/update?updateURL=x"), &[("updateURL", "x")])).await).await,
        failure(h.ServerUpdateV2Handler(call(h.app, "POST", &u("/update?updateURL=x&type=2"), &[("updateURL", "x")])).await).await,
    ];
    for (status, body) in replies {
        assert_eq!(status, 503, "{body}");
        assert!(body.contains("XMinioServerNotInitialized"), "{body}");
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
    let all = heal_params("/heal/", &[], "{\"recursive\":true}").unwrap();
    assert!(all.bucket.is_empty() && all.hs.Recursive);
}

#[test]
fn heal_params_reject_a_bad_target() {
    assert_eq!(heal_params("/heal/", &[("prefix", "p")], "{}").err(), Some(ErrHealMissingBucket));
    assert_eq!(heal_params("/heal/a", &[("bucket", "a")], "{}").err(), Some(ErrInvalidBucketName));
}

#[test]
fn heal_params_reject_conflicting_flags() {
    assert_eq!(heal_params("/heal/b?forceStart&forceStop", &[], "{}").err(), Some(ErrInvalidRequest));
    assert_eq!(heal_params("/heal/b?clientToken=t&forceStart", &[], "{}").err(), Some(ErrInvalidRequest));
    assert_eq!(heal_params("/heal/b?clientToken=t&forceStop", &[], "{}").err(), Some(ErrInvalidRequest));
    let hip = heal_params("/heal/?forceStart", &[], "{}").unwrap();
    assert!(hip.forceStart && !hip.forceStop);
}

#[test]
fn heal_params_read_the_body_only_without_a_token() {
    assert_eq!(heal_params("/heal/", &[], "").err(), Some(ErrRequestBodyParse), "the options are required");
    assert_eq!(heal_params("/heal/", &[], "{nope").err(), Some(ErrRequestBodyParse));
    let hip = heal_params("/heal/?clientToken=tok", &[], "{nope").unwrap();
    assert_eq!(hip.clientToken, "tok", "the body is ignored when a token is given");
}

#[test]
fn heal_reply_body() {
    let ctx = s3lite_ctx::Ctx::background();
    let ok = healResp { respBytes: b"{\"x\":1}".to_vec(), apiErr: noError.clone(), ..Default::default() };
    assert_eq!(&ok.body(&ctx, "/heal/")[..], b"{\"x\":1}");
    let failed = healResp { apiErr: errorCodes.ToAPIErr(ErrInvalidRequest), errBody: "stop it".to_string(), ..Default::default() };
    let text = String::from_utf8(failed.body(&ctx, "/heal/b").to_vec()).unwrap();
    assert!(text.contains("InvalidRequest") && text.contains("stop it") && text.contains("/heal/b"), "{text}");
    assert_eq!(failed.error().Description, "stop it");
    assert_eq!(healResp { apiErr: errorCodes.ToAPIErr(ErrInvalidRequest), ..Default::default() }.error().Description, errorCodes.ToAPIErr(ErrInvalidRequest).Description);
}
