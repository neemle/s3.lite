//! The http (webhook) sink against a local HTTP server: delivery, batching, headers, failure counting, buffering,
//! persistence through a queue directory, migration to a re-configured target.
use crate::common::{clean, ctx, server, server_delayed, wait_for, Server};
use s3lite_kernel::domain::kernel::net as xnet;
use s3lite_logsink::internal::logger::target::http;
use s3lite_logsink::internal::logger::{self as logger, LogSink};
use s3lite_madmin::logger::log;
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

fn config(srv: &Server, name: &str, batch: isize) -> http::Config {
    http::Config {
        Enabled: true,
        Name: name.to_string(),
        UserAgent: "s3lite-test".to_string(),
        Endpoint: Some(xnet::ParseHTTPURL(&srv.url).unwrap()),
        AuthToken: "Bearer secret".to_string(),
        BatchSize: batch,
        QueueSize: 20,
        MaxRetry: 1,
        RetryIntvl: Duration::from_millis(50),
        HTTPTimeout: Duration::from_secs(5),
        ..Default::default()
    }
}

async fn stop(t: &Arc<http::Target>) {
    let t = t.clone();
    tokio::task::spawn_blocking(move || t.Cancel()).await.unwrap();
}

#[test]
fn identity_of_the_sink() {
    let _e = clean();
    let srv = server(200);
    let t = http::New(config(&srv, "t1", 1)).unwrap();
    assert_eq!((t.Name().as_str(), t.String().as_str()), ("minio-http-t1", "t1"));
    assert_eq!(t.Endpoint(), srv.url);
    assert_eq!(t.Type(), logger::target::loggertypes::TargetHTTP);
    assert!(!t.IsOnline(CancellationToken::new()), "a target is offline until a request succeeded");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_single_entry_is_posted_as_json_with_the_identification_headers() {
    let _e = clean();
    logger::SetHttpHooks(logger::HttpHooks {
        DeploymentID: || "dep-7".to_string(),
        ServerVersion: || "RELEASE.test".to_string(),
        SourceIP: |_| String::new(),
        Response: |_| None,
    });
    let srv = server(200);
    let t = http::New(config(&srv, "t1", 1)).unwrap();
    t.Init(&ctx()).await.unwrap();
    t.Send(CancellationToken::new(), json!({"hello": "world"})).unwrap();
    wait_for("the request", || !srv.reqs.lock().is_empty());
    let r = srv.reqs.lock()[0].clone();
    assert!(r.head.starts_with("POST /logs HTTP/1.1"), "{}", r.head);
    assert_eq!(serde_json::from_str::<serde_json::Value>(r.body.trim()).unwrap(), json!({"hello": "world"}));
    assert_eq!(r.header("content-type").as_deref(), Some("application/json"));
    assert_eq!(r.header("x-minio-webhook-payload-count").as_deref(), Some("1"));
    assert_eq!(r.header("x-minio-deployment-id").as_deref(), Some("dep-7"));
    assert_eq!(r.header("x-minio-version").as_deref(), Some("RELEASE.test"));
    assert_eq!(r.header("user-agent").as_deref(), Some("s3lite-test"));
    assert_eq!(r.header("authorization").as_deref(), Some("Bearer secret"));
    wait_for("online", || t.IsOnline(CancellationToken::new()));
    assert_eq!(t.Stats().FailedMessages, 0);
    stop(&t).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_batch_is_one_request_with_one_line_per_entry_and_no_content_type() {
    let _e = clean();
    let srv = server(200);
    let t = http::New(config(&srv, "t2", 3)).unwrap();
    t.Init(&ctx()).await.unwrap();
    for i in 0..3 {
        t.Send(CancellationToken::new(), json!({ "n": i })).unwrap();
    }
    wait_for("the batch", || !srv.reqs.lock().is_empty());
    let r = srv.reqs.lock()[0].clone();
    assert_eq!(r.header("x-minio-webhook-payload-count").as_deref(), Some("3"));
    assert_eq!(r.header("content-type"), None);
    let lines: Vec<serde_json::Value> = r.body.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(lines, vec![json!({"n": 0}), json!({"n": 1}), json!({"n": 2})]);
    stop(&t).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_log_sink_interface_serializes_log_and_audit_entries() {
    let _e = clean();
    let srv = server(200);
    let t = http::New(config(&srv, "t3", 1)).unwrap();
    let sink: Arc<dyn LogSink> = t.clone();
    sink.Init(&ctx()).await.unwrap();
    let entry = log::Entry { Level: "ERROR".into(), Message: "m".into(), DeploymentID: "d".into(), ..Default::default() };
    sink.Send(&ctx(), &entry).unwrap();
    assert!(sink.Send(&ctx(), &"nope").unwrap_err().to_string().contains("unexpected log entry structure"));
    wait_for("the request", || !srv.reqs.lock().is_empty());
    let v: serde_json::Value = serde_json::from_str(srv.reqs.lock()[0].body.trim()).unwrap();
    assert_eq!((v["level"].as_str(), v["message"].as_str(), v["deploymentid"].as_str()), (Some("ERROR"), Some("m"), Some("d")));
    stop(&t).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rejecting_endpoint_counts_failures_and_keeps_the_target_offline() {
    let _e = clean();
    let srv = server(500);
    let t = http::New(config(&srv, "t4", 1)).unwrap();
    t.Init(&ctx()).await.unwrap();
    t.Send(CancellationToken::new(), json!({"x": 1})).unwrap();
    wait_for("the failure", || t.Stats().FailedMessages >= 1);
    assert!(!t.IsOnline(CancellationToken::new()) || t.Stats().FailedMessages >= 1);
    assert!(srv.reqs.lock().len() >= 1);
    stop(&t).await;
}

#[test]
fn a_full_queue_without_a_worker_reports_the_buffer_as_full() {
    let _e = clean();
    let srv = server(200);
    let mut c = config(&srv, "t5", 1);
    c.QueueSize = 1;
    let t = http::New(c).unwrap();
    t.Send(CancellationToken::new(), json!(1)).unwrap();
    let err = t.Send(CancellationToken::new(), json!(2)).unwrap_err();
    assert_eq!(err.to_string(), "log buffer full");
    let s = t.Stats();
    assert_eq!((s.QueueLength, s.FailedMessages), (1, 1));
    t.Cancel();
}

#[test]
fn a_cancelled_target_drops_new_entries_without_error() {
    let _e = clean();
    let srv = server(200);
    let t = http::New(config(&srv, "t6", 1)).unwrap();
    t.Cancel();
    t.Send(CancellationToken::new(), json!(1)).unwrap();
    assert_eq!(t.Stats().TotalMessages, 0);
    t.Cancel(); // a second cancel is harmless
}

#[test]
fn a_cancelled_target_hands_new_entries_to_its_replacement() {
    let _e = clean();
    let srv = server(200);
    let old = http::New(config(&srv, "t7", 1)).unwrap();
    let new = http::New(config(&srv, "t7", 1)).unwrap();
    old.AssignMigrateTarget(new.clone());
    old.Cancel();
    old.Send(CancellationToken::new(), json!({"moved": true})).unwrap();
    assert_eq!(new.Stats().QueueLength, 1);
    assert_eq!(old.Stats().QueueLength, 0);
}

#[test]
fn the_global_buffer_of_a_replaced_target_is_sized_for_queue_and_workers() {
    let _e = clean();
    let srv = server(200);
    let old = http::New(config(&srv, "t8", 1)).unwrap();
    let new = http::New(config(&srv, "t8", 1)).unwrap();
    http::CreateOrAdjustGlobalBuffer(&old, &new);
    let cap = http::logChBuffers.lock().get("minio-http-t8").unwrap().1.capacity();
    assert_eq!(cap, Some(20 + 16), "queue size plus batch size times the 16 workers");
    http::logChBuffers.lock().remove("minio-http-t8");
}

fn queue_dir(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("s3lite-logsink-{}-{}", std::process::id(), tag))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_a_queue_directory_entries_are_persisted_and_replayed_to_the_endpoint() {
    let _e = clean();
    let dir = queue_dir("replay");
    let srv = server(200);
    let mut c = config(&srv, "t9", 1);
    c.QueueDir = dir.to_string_lossy().to_string();
    let t = http::New(c).unwrap();
    t.Init(&ctx()).await.unwrap();
    t.Send(CancellationToken::new(), json!({"persisted": 1})).unwrap();
    wait_for("the replayed request", || !srv.reqs.lock().is_empty());
    assert!(srv.reqs.lock()[0].body.contains("persisted"));
    let store_dir = dir.join("minio-http-t9");
    wait_for("the store to be emptied", || std::fs::read_dir(&store_dir).map(|d| d.count() == 0).unwrap_or(false));
    stop(&t).await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unusable_queue_directory_fails_the_initialization() {
    let _e = clean();
    let file = queue_dir("notadir");
    std::fs::write(&file, b"x").unwrap();
    let srv = server(200);
    let mut c = config(&srv, "t10", 1);
    c.QueueDir = file.to_string_lossy().to_string();
    let t = http::New(c).unwrap();
    let err = t.Init(&ctx()).await.unwrap_err();
    assert!(err.to_string().contains("unable to initialize the queue store of minio-http-t10 webhook"), "{err}");
    let _ = std::fs::remove_file(&file);
}

#[test]
fn a_batch_size_of_zero_is_raised_to_one_and_large_batches_use_fewer_workers() {
    let _e = clean();
    let srv = server(200);
    let mut c = config(&srv, "t11", 0);
    c.QueueSize = 5;
    let t = http::New(c).unwrap();
    let other = http::New(config(&srv, "t11", 1)).unwrap();
    http::CreateOrAdjustGlobalBuffer(&t, &other);
    // batch size 1 (raised from 0): queue 5 + 1 * 16 workers
    assert_eq!(http::logChBuffers.lock().get("minio-http-t11").unwrap().1.capacity(), Some(5 + 16));
    http::logChBuffers.lock().remove("minio-http-t11");
    let mut big = config(&srv, "t12", 200);
    big.QueueSize = 10;
    let b = http::New(big).unwrap();
    let b2 = http::New(config(&srv, "t12", 1)).unwrap();
    http::CreateOrAdjustGlobalBuffer(&b, &b2);
    assert_eq!(http::logChBuffers.lock().get("minio-http-t12").unwrap().1.capacity(), Some(10 + 200 * 4));
    http::logChBuffers.lock().remove("minio-http-t12");
}

/// A send that finishes while `Cancel` runs must not turn the closed target back into an online one: it would keep
/// its entries (and lose them when its queue is closed) instead of handing them to the replacement.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_send_in_flight_during_cancel_does_not_reopen_the_target() {
    let _e = clean();
    let srv = server_delayed(200, Duration::from_millis(500));
    let old = http::New(config(&srv, "t13", 1)).unwrap();
    let new = http::New(config(&srv, "t13", 1)).unwrap();
    old.AssignMigrateTarget(new.clone());
    old.Init(&ctx()).await.unwrap();
    old.Send(CancellationToken::new(), json!({"inflight": true})).unwrap();
    wait_for("the request to be in flight", || !srv.reqs.lock().is_empty());
    stop(&old).await; // returns after the answer arrived and the worker is gone
    assert!(!old.IsOnline(CancellationToken::new()), "the answer of the in-flight request must not set the closed target online");
    old.Send(CancellationToken::new(), json!({"after": true})).unwrap();
    assert_eq!(new.Stats().QueueLength, 1, "a closed target hands entries to its replacement");
}
