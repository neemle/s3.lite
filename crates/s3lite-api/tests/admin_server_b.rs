//! The admin handlers of the speed tests, trace, console log, KMS and background heal status as native handlers: routing by
//! method and query, the JSON error before the object layer exists, the helpers that parse their input, and the streamed
//! reply the long calls share.
use axum::body::Body;
use bytes::Bytes;
use s3lite_api::cmd::rest_kit::{AdminCall, Frame, RestReq, StreamKind, chunk_frames, json_line, pump, stream_reply};
use s3lite_api::cmd::*;
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use std::time::Duration;
use tower::ServiceExt;

async fn call(router: axum::Router, method: &str, uri: &str) -> http::Response<Body> {
    let req = http::Request::builder().method(method).uri(uri).body(Body::empty()).unwrap();
    router.oneshot(req).await.unwrap()
}

async fn status(router: axum::Router, method: &str, uri: &str) -> u16 {
    call(router, method, uri).await.status().as_u16()
}

/// A state that serves the heal routes (they are registered for erasure setups only).
fn erasure_state() -> &'static AppState {
    let st: &'static AppState = Box::leak(Box::new(AppState::new()));
    st.rt.is_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    st
}

/// The routes of this lane with the method they are served for.
const ROUTES: &[(&str, &str)] = &[
    ("POST", "/minio/admin/v3/speedtest"),
    ("POST", "/minio/admin/v3/speedtest/object"),
    ("POST", "/minio/admin/v3/speedtest/drive"),
    ("POST", "/minio/admin/v3/speedtest/net"),
    ("POST", "/minio/admin/v3/speedtest/site"),
    ("POST", "/minio/admin/v3/speedtest/client/devnull"),
    ("POST", "/minio/admin/v3/speedtest/client/devnull/extratime"),
    ("GET", "/minio/admin/v3/trace"),
    ("GET", "/minio/admin/v3/log"),
    ("POST", "/minio/admin/v3/kms/status"),
    ("POST", "/minio/admin/v3/kms/key/create?key-id=my-key"),
    ("GET", "/minio/admin/v3/kms/key/status"),
    ("POST", "/minio/admin/v3/background-heal/status"),
];

fn other_method(method: &str) -> &'static str {
    if method == "GET" { "DELETE" } else { "GET" }
}

#[tokio::test(flavor = "multi_thread")]
async fn routes_are_served_for_their_method_only() {
    let st = erasure_state();
    for (method, uri) in ROUTES {
        let served = status(adminRoutes(st, true), method, uri).await;
        assert!(served != 404 && served != 405, "{method} {uri}: {served}");
        let other = other_method(method);
        assert_eq!(status(adminRoutes(st, true), other, uri).await, 405, "{other} {uri}: known path, other method");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn create_key_needs_its_query() {
    let st = erasure_state();
    assert_eq!(status(adminRoutes(st, true), "POST", "/minio/admin/v3/kms/key/create").await, 404, "key-id missing");
}

#[tokio::test(flavor = "multi_thread")]
async fn heal_status_exists_for_erasure_setups_only() {
    let st: &'static AppState = Box::leak(Box::new(AppState::new()));
    assert_eq!(status(adminRoutes(st, true), "POST", "/minio/admin/v3/background-heal/status").await, 404, "single drive setups have no heal routes");
}

/// Without an object layer every route that needs one answers the JSON error, with the standard headers.
#[tokio::test(flavor = "multi_thread")]
async fn routes_without_object_layer_answer_server_not_initialized() {
    let st = erasure_state();
    for (method, uri) in ROUTES.iter().filter(|(_, uri)| !uri.ends_with("/trace")) {
        let resp = call(adminRoutes(st, true), method, uri).await;
        assert_eq!(resp.status().as_u16(), 503, "{method} {uri}");
        assert_eq!(resp.headers().get("content-type").map(|v| v.to_str().unwrap()), Some("application/json"), "{uri}");
        assert!(resp.headers().contains_key("x-amz-request-id"), "{uri}: standard headers");
        let body = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap();
        assert!(String::from_utf8_lossy(&body).contains("XMinioServerNotInitialized"), "{uri}");
    }
}

/// The trace needs no object layer: an unsigned call is answered by the authentication, in the JSON error format.
#[tokio::test(flavor = "multi_thread")]
async fn trace_answers_the_authentication_error_without_object_layer() {
    let resp = call(adminRoutes(app(), true), "GET", "/minio/admin/v3/trace").await;
    assert!(resp.status().as_u16() >= 400);
    assert_eq!(resp.headers().get("content-type").map(|v| v.to_str().unwrap()), Some("application/json"));
    let body = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap();
    assert!(!String::from_utf8_lossy(&body).contains("XMinioServerNotInitialized"));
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
    assert_eq!(consoleLogKind(""), s3lite_api::madmin::LogMaskAll);
    assert_eq!(consoleLogKind("junk"), s3lite_api::madmin::LogMaskAll);
}

/// A call as the route table builds it, for the helpers that need one.
fn admin_call() -> AdminCall {
    let req = http::Request::builder().method("POST").uri("/minio/admin/v3/speedtest").body(Body::empty()).unwrap();
    AdminCall { app: app(), api: "Test", r: RestReq::new(req), ctx: Ctx::background(), vars: HashMap::new() }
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
