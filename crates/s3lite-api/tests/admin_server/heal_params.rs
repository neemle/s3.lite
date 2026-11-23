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
use crate::routes_query::{call, fresh, query};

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
pub(super) fn admin_call() -> AdminCall {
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
