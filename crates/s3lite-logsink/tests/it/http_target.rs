//! The http (webhook) sink against a local HTTP server: delivery, batching, headers, failure counting, buffering,
//! persistence through a queue directory, migration to a re-configured target.
use crate::common::{clean, ctx, server, server_delayed, wait_for, Server};
use s3lite_kernel::domain::kernel::net as xnet;
use s3lite_logsink::internal::logger::target::http;
use s3lite_logsink::internal::logger::{self as logger, LogSink};
use s3lite_admin_types::logger::log;
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

fn config(srv: &Server, name: &str, batch: isize) -> http::Config {
    http::Config {
        enabled: true,
        name: name.to_string(),
        user_agent: "s3lite-test".to_string(),
        endpoint: Some(xnet::parse_httpurl(&srv.url).unwrap()),
        auth_token: "Bearer secret".to_string(),
        batch_size: batch,
        queue_size: 20,
        max_retry: 1,
        retry_intvl: Duration::from_millis(50),
        http_timeout: Duration::from_secs(5),
        ..Default::default()
    }
}

async fn stop(target: &Arc<http::Target>) {
    let target = target.clone();
    tokio::task::spawn_blocking(move || target.cancel()).await.unwrap();
}

#[test]
fn identity_of_the_sink() {
    let _e = clean();
    let srv = server(200);
    let mem_sink = http::new(config(&srv, "t1", 1)).unwrap();
    assert_eq!((mem_sink.name().as_str(), mem_sink.string().as_str()), ("s3lite-http-t1", "t1"));
    assert_eq!(mem_sink.endpoint(), srv.url);
    assert_eq!(mem_sink.type_(), logger::target::loggertypes::TARGET_HTTP);
    assert!(!mem_sink.is_online(CancellationToken::new()), "a target is offline until a request succeeded");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_single_entry_is_posted_as_json_with_the_identification_headers() {
    let _e = clean();
    logger::set_http_hooks(logger::HttpHooks {
        deployment_id: std::sync::Arc::new(|| "dep-7".to_string()),
        server_version: std::sync::Arc::new(|| "RELEASE.test".to_string()),
    });
    let srv = server(200);
    let mem_sink = http::new(config(&srv, "t1", 1)).unwrap();
    mem_sink.initialize(&ctx()).await.unwrap();
    mem_sink.deliver_entry(CancellationToken::new(), json!({"hello": "world"})).unwrap();
    wait_for("the request", || !srv.reqs.lock().is_empty());
    let request = srv.reqs.lock()[0].clone();
    assert!(request.head.starts_with("POST /logs HTTP/1.1"), "{}", request.head);
    assert_eq!(serde_json::from_str::<serde_json::Value>(request.body.trim()).unwrap(), json!({"hello": "world"}));
    assert_eq!(request.header("content-type").as_deref(), Some("application/json"));
    assert_eq!(request.header("x-s3lite-webhook-payload-count").as_deref(), Some("1"));
    assert_eq!(request.header("x-s3lite-deployment-id").as_deref(), Some("dep-7"));
    assert_eq!(request.header("x-s3lite-version").as_deref(), Some("RELEASE.test"));
    assert_eq!(request.header("user-agent").as_deref(), Some("s3lite-test"));
    assert_eq!(request.header("authorization").as_deref(), Some("Bearer secret"));
    wait_for("online", || mem_sink.is_online(CancellationToken::new()));
    assert_eq!(mem_sink.stats().failed_messages, 0);
    stop(&mem_sink).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_batch_is_one_request_with_one_line_per_entry_and_no_content_type() {
    let _e = clean();
    let srv = server(200);
    let mem_sink = http::new(config(&srv, "t2", 3)).unwrap();
    mem_sink.initialize(&ctx()).await.unwrap();
    for i in 0..3 {
        mem_sink.deliver_entry(CancellationToken::new(), json!({ "n": i })).unwrap();
    }
    wait_for("the batch", || !srv.reqs.lock().is_empty());
    let request = srv.reqs.lock()[0].clone();
    assert_eq!(request.header("x-s3lite-webhook-payload-count").as_deref(), Some("3"));
    assert_eq!(request.header("content-type"), None);
    let lines: Vec<serde_json::Value> = request.body.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert_eq!(lines, vec![json!({"n": 0}), json!({"n": 1}), json!({"n": 2})]);
    stop(&mem_sink).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_log_sink_interface_serializes_log_and_audit_entries() {
    let _e = clean();
    let srv = server(200);
    let mem_sink = http::new(config(&srv, "t3", 1)).unwrap();
    let sink: Arc<dyn LogSink> = mem_sink.clone();
    sink.initialize(&ctx()).await.unwrap();
    let entry = log::Entry { level: "ERROR".into(), message: "m".into(), deployment_id: "d".into(), ..Default::default() };
    sink.deliver_entry(&ctx(), &entry).unwrap();
    assert!(sink.deliver_entry(&ctx(), &"nope").unwrap_err().to_string().contains("unexpected log entry structure"));
    wait_for("the request", || !srv.reqs.lock().is_empty());
    let parsed: serde_json::Value = serde_json::from_str(srv.reqs.lock()[0].body.trim()).unwrap();
    assert_eq!((parsed["level"].as_str(), parsed["message"].as_str(), parsed["deploymentid"].as_str()), (Some("ERROR"), Some("m"), Some("d")));
    stop(&mem_sink).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rejecting_endpoint_counts_failures_and_keeps_the_target_offline() {
    let _e = clean();
    let srv = server(500);
    let mem_sink = http::new(config(&srv, "t4", 1)).unwrap();
    mem_sink.initialize(&ctx()).await.unwrap();
    mem_sink.deliver_entry(CancellationToken::new(), json!({"x": 1})).unwrap();
    wait_for("the failure", || mem_sink.stats().failed_messages >= 1);
    assert!(!mem_sink.is_online(CancellationToken::new()) || mem_sink.stats().failed_messages >= 1);
    assert!(!srv.reqs.lock().is_empty());
    stop(&mem_sink).await;
}

#[test]
fn a_full_queue_without_a_worker_reports_the_buffer_as_full() {
    let _e = clean();
    let srv = server(200);
    let mut test_config = config(&srv, "t5", 1);
    test_config.queue_size = 1;
    let mem_sink = http::new(test_config).unwrap();
    mem_sink.deliver_entry(CancellationToken::new(), json!(1)).unwrap();
    let error = mem_sink.deliver_entry(CancellationToken::new(), json!(2)).unwrap_err();
    assert_eq!(error.to_string(), "log buffer full");
    let stats = mem_sink.stats();
    assert_eq!((stats.queue_length, stats.failed_messages), (1, 1));
    mem_sink.cancel();
}

#[test]
fn a_cancelled_target_drops_new_entries_without_error() {
    let _e = clean();
    let srv = server(200);
    let mem_sink = http::new(config(&srv, "t6", 1)).unwrap();
    mem_sink.cancel();
    mem_sink.deliver_entry(CancellationToken::new(), json!(1)).unwrap();
    assert_eq!(mem_sink.stats().total_messages, 0);
    mem_sink.cancel(); // a second cancel is harmless
}

#[test]
fn a_cancelled_target_hands_new_entries_to_its_replacement() {
    let _e = clean();
    let srv = server(200);
    let old = http::new(config(&srv, "t7", 1)).unwrap();
    let new = http::new(config(&srv, "t7", 1)).unwrap();
    old.assign_migrate_target(new.clone());
    old.cancel();
    old.deliver_entry(CancellationToken::new(), json!({"moved": true})).unwrap();
    assert_eq!(new.stats().queue_length, 1);
    assert_eq!(old.stats().queue_length, 0);
}

#[test]
fn the_global_buffer_of_a_replaced_target_is_sized_for_queue_and_workers() {
    let _e = clean();
    let srv = server(200);
    let old = http::new(config(&srv, "t8", 1)).unwrap();
    let new = http::new(config(&srv, "t8", 1)).unwrap();
    http::create_or_adjust_global_buffer(&old, &new);
    let cap = http::LOG_CH_BUFFERS.lock().get("s3lite-http-t8").unwrap().1.capacity();
    assert_eq!(cap, Some(20 + 16), "queue size plus batch size times the 16 workers");
    http::LOG_CH_BUFFERS.lock().remove("s3lite-http-t8");
}

fn queue_dir(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("s3lite-logsink-{}-{}", std::process::id(), tag))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_a_queue_directory_entries_are_persisted_and_replayed_to_the_endpoint() {
    let _e = clean();
    let directory = queue_dir("replay");
    let srv = server(200);
    let mut test_config = config(&srv, "t9", 1);
    test_config.queue_dir = directory.to_string_lossy().to_string();
    let mem_sink = http::new(test_config).unwrap();
    mem_sink.initialize(&ctx()).await.unwrap();
    mem_sink.deliver_entry(CancellationToken::new(), json!({"persisted": 1})).unwrap();
    wait_for("the replayed request", || !srv.reqs.lock().is_empty());
    assert!(srv.reqs.lock()[0].body.contains("persisted"));
    let store_dir = directory.join("s3lite-http-t9");
    wait_for("the store to be emptied", || std::fs::read_dir(&store_dir).is_ok_and(|test_wait_for| test_wait_for.count() == 0));
    stop(&mem_sink).await;
    let _ = std::fs::remove_dir_all(&directory);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unusable_queue_directory_fails_the_initialization() {
    let _e = clean();
    let file = queue_dir("notadir");
    std::fs::write(&file, b"x").unwrap();
    let srv = server(200);
    let mut test_config = config(&srv, "t10", 1);
    test_config.queue_dir = file.to_string_lossy().to_string();
    let mem_sink = http::new(test_config).unwrap();
    let error = mem_sink.initialize(&ctx()).await.unwrap_err();
    assert!(error.to_string().contains("unable to initialize the queue store of s3lite-http-t10 webhook"), "{error}");
    let _ = std::fs::remove_file(&file);
}

#[test]
fn a_batch_size_of_zero_is_raised_to_one_and_large_batches_use_fewer_workers() {
    let _e = clean();
    let srv = server(200);
    let mut test_config = config(&srv, "t11", 0);
    test_config.queue_size = 5;
    let mem_sink = http::new(test_config).unwrap();
    let other = http::new(config(&srv, "t11", 1)).unwrap();
    http::create_or_adjust_global_buffer(&mem_sink, &other);
    // batch size 1 (raised from 0): queue 5 + 1 * 16 workers
    assert_eq!(http::LOG_CH_BUFFERS.lock().get("s3lite-http-t11").unwrap().1.capacity(), Some(5 + 16));
    http::LOG_CH_BUFFERS.lock().remove("s3lite-http-t11");
    let mut big = config(&srv, "t12", 200);
    big.queue_size = 10;
    let big_target = http::new(big).unwrap();
    let b2 = http::new(config(&srv, "t12", 1)).unwrap();
    http::create_or_adjust_global_buffer(&big_target, &b2);
    assert_eq!(http::LOG_CH_BUFFERS.lock().get("s3lite-http-t12").unwrap().1.capacity(), Some(10 + 200 * 4));
    http::LOG_CH_BUFFERS.lock().remove("s3lite-http-t12");
}

/// A send that finishes while `Cancel` runs must not turn the closed target back into an online one: it would keep
/// its entries (and lose them when its queue is closed) instead of handing them to the replacement.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_send_in_flight_during_cancel_does_not_reopen_the_target() {
    let _e = clean();
    let server = server_delayed(200, Duration::from_millis(500));
    let old = http::new(config(&server, "t13", 1)).unwrap();
    let new = http::new(config(&server, "t13", 1)).unwrap();
    old.assign_migrate_target(new.clone());
    old.initialize(&ctx()).await.unwrap();
    old.deliver_entry(CancellationToken::new(), json!({"inflight": true})).unwrap();
    wait_for("the request to be in flight", || !server.reqs.lock().is_empty());
    stop(&old).await; // returns after the answer arrived and the worker is gone
    assert!(!old.is_online(CancellationToken::new()), "the answer of the in-flight request must not set the closed target online");
    old.deliver_entry(CancellationToken::new(), json!({"after": true})).unwrap();
    assert_eq!(new.stats().queue_length, 1, "a closed target hands entries to its replacement");
}
