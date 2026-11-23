//! The log and the trace streams of the admin API: what a log kind asks for, the encoder of the console log, the trace
//! filters, and the streams of a server whose subscribers are used up.
use super::server::TestServer;
use crate::admin_types;
use crate::admin_types::logger::log;
use crate::cmd::node;
use crate::cmd::admin_handlers::{console_log_kind, should_trace, spawn_console_encoder};
use s3lite_metacache::cmd::console;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_services::cmd::{
    AuthPorts, IamStoreSlots, LifecycleSysHandle, LogSubscription, PoolDecommissionControl,
    TierConfigEditing, event, pools,
};
use s3lite_types::cmd::endpoint::{EndpointServerPools, Endpoints, PoolEndpoints, new_endpoint};
use s3lite_xl_storage::host::XlStorageHost;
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
use futures::StreamExt;
use s3lite_ctx::Ctx;
use std::time::Duration;
use tokio::sync::mpsc;

fn entry(level: &str, node: &str, message: &str) -> log::Info {
    let time = s3lite_time::Timestamp::now();
    log::Info { entry: log::Entry { level: level.to_string(), time, message: message.to_string(), ..Default::default() }, console_msg: message.to_string(), node_name: node.to_string() }
}

fn traced(trace_type: admin_types::TraceType, path: &str, status: i32, duration: Duration) -> admin_types::TraceInfo {
    let http = admin_types::TraceHTTPStats { req_info: admin_types::TraceRequestInfo { path: path.to_string(), ..Default::default() }, resp_info: admin_types::TraceResponseInfo { status_code: status, ..Default::default() }, ..Default::default() };
    admin_types::TraceInfo { trace_type, duration, http: Some(http), ..Default::default() }
}

/// What a stream sends until it has sent the needle (or the time is up).
async fn stream_has(response: axum::response::Response, needle: &str) -> bool {
    let mut stream = response.into_body().into_data_stream();
    let mut received = Vec::new();
    while let Ok(Some(chunk)) = tokio::time::timeout(Duration::from_secs(5), stream.next()).await {
        received.extend_from_slice(&chunk.unwrap());
        if String::from_utf8_lossy(&received).contains(needle) {
            return true;
        }
    }
    false
}

#[test]
fn a_log_kind_asks_for_its_logs_and_an_unknown_one_for_all() {
    assert_eq!(console_log_kind(""), admin_types::LOG_MASK_ALL);
    assert_eq!(console_log_kind("nonsense"), admin_types::LOG_MASK_ALL);
    assert_eq!(console_log_kind("error"), admin_types::LOG_MASK_ERROR);
}

#[test]
fn a_trace_is_kept_for_its_type_its_duration_its_path_and_its_status() {
    let options = |configure: fn(&mut admin_types::ServiceTraceOpts)| {
        let mut options = admin_types::ServiceTraceOpts { s3: true, ..Default::default() };
        configure(&mut options);
        options
    };
    let slow = Duration::from_secs(2);
    let s3_call = traced(admin_types::TRACE_S3, "/bucket/object", 200, slow);
    assert!(should_trace(&s3_call, &options(|_| {})));
    assert!(!should_trace(&traced(admin_types::TRACE_STORAGE, "", 0, slow), &options(|_| {})), "a type nobody asked for");
    assert!(!should_trace(&s3_call, &options(|options| options.threshold = Duration::from_secs(5))), "faster than the threshold");
    assert!(should_trace(&s3_call, &options(|options| options.threshold = Duration::from_secs(1))), "slower than the threshold");
    let internal_call = traced(admin_types::TRACE_S3, "/minio/health/live", 200, slow);
    assert!(!should_trace(&internal_call, &options(|_| {})), "an internal path is traced when asked for");
    assert!(should_trace(&internal_call, &options(|options| options.internal = true)));
    assert!(!should_trace(&s3_call, &options(|options| options.only_errors = true)), "a success is no error");
    assert!(should_trace(&traced(admin_types::TRACE_S3, "/bucket", 503, slow), &options(|options| options.only_errors = true)));
    assert!(should_trace(&traced(admin_types::TRACE_STORAGE, "", 0, slow), &admin_types::ServiceTraceOpts { storage: true, only_errors: true, ..Default::default() }), "a trace of no HTTP call is not filtered by status");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_encoder_of_the_console_log_sends_what_the_node_and_the_kind_ask_for() {
    let ctx = Ctx::background().child();
    let (entries, received) = mpsc::channel(8);
    let (encoded_tx, mut encoded) = mpsc::channel(8);
    spawn_console_encoder(ctx.clone(), "node-1".to_string(), admin_types::LOG_MASK_ERROR, received, encoded_tx);
    entries.send(entry("ERROR", "node-2", "of another node")).await.unwrap();
    entries.send(entry("INFO", "node-1", "of another kind")).await.unwrap();
    entries.send(entry("ERROR", "node-1", "wanted")).await.unwrap();
    let line = String::from_utf8(encoded.recv().await.expect("a line")).unwrap();
    assert!(line.contains("wanted") && line.ends_with('\n'), "{line}");
    drop(entries);
    assert!(encoded.recv().await.is_none(), "the encoder ends with its entries");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_encoder_of_the_console_log_ends_with_the_request() {
    let ctx = Ctx::background().child();
    let (entries, received) = mpsc::channel(8);
    let (encoded_tx, mut encoded) = mpsc::channel(1);
    spawn_console_encoder(ctx.clone(), String::new(), admin_types::LOG_MASK_ALL, received, encoded_tx);
    ctx.cancel();
    assert!(encoded.recv().await.is_none(), "a request that ended while the encoder waits for entries");
    drop(entries);
    let ctx = Ctx::background().child();
    let (entries, received) = mpsc::channel(8);
    let (encoded_tx, mut encoded) = mpsc::channel(1);
    spawn_console_encoder(ctx.clone(), String::new(), admin_types::LOG_MASK_ALL, received, encoded_tx);
    for message in ["first", "second", "third"] {
        entries.send(entry("INFO", "", message)).await.unwrap();
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    ctx.cancel();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let mut lines = Vec::new();
    while let Some(line) = encoded.recv().await {
        lines.push(String::from_utf8(line).unwrap());
    }
    assert_eq!(lines.len(), 1, "the line that was waiting for the reader goes with the request: {lines:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_log_of_the_console_reaches_a_client_and_is_refused_without_a_console_or_a_subscriber() {
    let server = TestServer::start("console-log").await;
    let console = server.app.tele.console_sys.read().clone().expect("the console logger");
    let response = server.open(server.call("GET", "/api/v1/log?limit=5&logType=error")).await;
    assert_eq!(response.status(), 200);
    console.pubsub.publish(entry("ERROR", "", "a message of the console"));
    assert!(stream_has(response, "a message of the console").await);
    let held = Ctx::background();
    let mut subscriptions = 0;
    loop {
        let (sender, _) = mpsc::channel(1);
        if console.subscribe(sender, held.to_token().clone(), LogSubscription { node: "", last: 1, log_kind: admin_types::LOG_MASK_ALL, filter: None }).await.is_err() {
            break;
        }
        subscriptions += 1;
        assert!(subscriptions < 100, "the subscribers are limited");
    }
    assert_eq!(server.get("/api/v1/log").await.status, 500, "no subscriber is left for the request");
    *server.app.tele.console_sys.write() = None;
    assert_eq!(server.get("/api/v1/log").await.status, 500, "a server without a console logger");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_trace_reaches_a_client_and_is_refused_for_bad_options_or_without_a_subscriber() {
    let server = TestServer::start("trace-stream").await;
    let response = server.open(server.call("GET", "/api/v1/trace?s3=true&bootstrap=true")).await;
    assert_eq!(response.status(), 200);
    let mut event = traced(admin_types::TRACE_S3, "/bucket/object", 200, Duration::from_secs(1));
    event.func_name = "the-traced-call".to_string();
    server.app.tele.trace.publish(event);
    assert!(stream_has(response, "the-traced-call").await);
    assert_eq!(server.get("/api/v1/trace?threshold=often").await.status, 400);
    assert_eq!(server.put("/api/v1/users/nobody", r#"{"secretKey":"nobody-secret-12","status":"enabled"}"#).await.status, 200);
    assert_eq!(server.send(server.call("GET", "/api/v1/trace").as_user("nobody", "nobody-secret-12")).await.status, 403);
    let held = Ctx::background();
    let mut subscriptions = 0;
    loop {
        let (sender, _) = mpsc::channel(1);
        let options = crate::internal::pubsub::SubscribeJSONOpts::<admin_types::TraceInfo> { filter: None, tracker: None, byte_buffer: None };
        if server.app.tele.trace.subscribe_json(admin_types::TRACE_S3, sender, held.to_token().clone(), options).is_err() {
            break;
        }
        subscriptions += 1;
        assert!(subscriptions < 100, "the subscribers are limited");
    }
    assert_eq!(server.get("/api/v1/trace").await.status, 500, "no subscriber is left for the request");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_streams_ask_the_peers_of_the_cluster_for_their_entries() {
    let server = TestServer::start("streams-peers").await;
    let mut pools = EndpointServerPools::default();
    let endpoints = ["http://peer-one.invalid:9000/data", "http://peer-two.invalid:9000/data"].map(|arg| new_endpoint(arg).expect(arg));
    pools.add_entry(PoolEndpoints { endpoints: Endpoints(endpoints.to_vec()), ..Default::default() }).expect("a pool");
    *server.app.cells.rt.endpoints.write() = pools;
    server.app.cells.rt.is_dist_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    for path in ["/api/v1/log?node=peer-one.invalid", "/api/v1/log", "/api/v1/trace?s3=true"] {
        let response = server.open(server.call("GET", path)).await;
        assert_eq!(response.status(), 200, "{path}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_log_needs_its_admin_action() {
    let server = TestServer::start("log-denied").await;
    assert_eq!(server.put("/api/v1/users/nobody", r#"{"secretKey":"nobody-secret-12","status":"enabled"}"#).await.status, 200);
    let denied = server.send(server.call("GET", "/api/v1/log").as_user("nobody", "nobody-secret-12")).await;
    assert_eq!(denied.status, 403);
}
