use s3lite_kernel::domain::kernel::net as xnet;
use crate::common::{clean, ctx, wait_for};
use anyhow::Result;
use async_trait::async_trait;
use bytes::Bytes;
use parking_lot::Mutex;
use s3lite_kernel::domain::kernel::roundtrip::{HttpRequest, HttpResponse, ReqBody, RoundTripper};
use s3lite_logsink::internal::logger::target::http;
use s3lite_logsink::internal::logger::LogSink;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use crate::http_faults::answer::Answer;
use crate::http_faults::scripted::Scripted;

pub(super) fn config(transport: &Arc<Scripted>, name: &str) -> http::Config {
    http::Config {
        enabled: true,
        name: name.to_string(),
        user_agent: "s3lite-test".to_string(),
        endpoint: Some(xnet::parse_httpurl("http://logs.test/ingest").unwrap()),
        batch_size: 1,
        queue_size: 20,
        max_retry: 1,
        retry_intvl: Duration::from_millis(20),
        http_timeout: Duration::from_secs(5),
        transport: Some(transport.clone() as Arc<dyn RoundTripper>),
        ..Default::default()
    }
}

fn payload(bytes: &[u8], count: isize) -> http::Payload<'_> {
    http::Payload { bytes, count, content_type: "application/json" }
}

pub(super) async fn stop(target: &Arc<http::Target>) {
    let target = target.clone();
    tokio::task::spawn_blocking(move || target.cancel()).await.unwrap();
}

/// A log callback that keeps the messages it was given.
pub(super) fn recording(config: &mut http::Config) -> Arc<Mutex<Vec<String>>> {
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let sink = seen.clone();
    config.log_once_if = Some(Arc::new(move |_context, error, id| sink.lock().push(format!("{id}: {error}"))));
    seen
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_forbidden_answer_names_the_auth_token_and_other_statuses_the_endpoint() {
    let _e = clean();
    let transport = Scripted::new(vec![Answer::Status(403), Answer::Status(502)]);
    let target = http::new(config(&transport, "forbidden")).unwrap();
    let error = target.send(CancellationToken::new(), &payload(b"{}", 1), Duration::from_secs(5)).await.unwrap_err().to_string();
    assert!(error.contains("please check if your auth token is correctly set"), "{error}");
    let error = target.send(CancellationToken::new(), &payload(b"{}", 1), Duration::from_secs(5)).await.unwrap_err().to_string();
    assert!(error.contains("returned '502 Bad Gateway', please check your endpoint configuration"), "{error}");
    assert_eq!(target.stats().failed_messages, 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_a_missing_host_or_network_takes_an_online_target_offline() {
    let _e = clean();
    let transport = Scripted::new(vec![Answer::Status(200), Answer::Fail("the proxy is confused"), Answer::Fail("dial tcp 10.0.0.9:80: connection refused")]);
    let target = http::new(config(&transport, "offline")).unwrap();
    let send = || async { target.send(CancellationToken::new(), &payload(b"{}", 3), Duration::from_secs(5)).await };
    send().await.unwrap();
    assert!(target.is_online(CancellationToken::new()));
    assert!(send().await.unwrap_err().to_string().contains("the proxy is confused"));
    assert!(target.is_online(CancellationToken::new()), "a failure that says nothing about the network does not change the status");
    assert!(send().await.is_err());
    assert!(!target.is_online(CancellationToken::new()));
    assert_eq!(target.stats().failed_messages, 6, "every event of a failed batch counts");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_peer_that_never_answers_is_cut_off_by_the_timeout_or_the_context() {
    let _e = clean();
    let transport = Scripted::new(vec![Answer::Hang, Answer::Hang]);
    let target = http::new(config(&transport, "hang")).unwrap();
    let error = target.send(CancellationToken::new(), &payload(b"{}", 1), Duration::from_millis(30)).await.unwrap_err().to_string();
    assert!(error.contains("context deadline exceeded"), "{error}");
    let token = CancellationToken::new();
    let trigger = token.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(30)).await;
        trigger.cancel();
    });
    let error = target.send(token, &payload(b"{}", 1), Duration::from_secs(30)).await.unwrap_err().to_string();
    assert!(error.contains("context canceled"), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_auth_token_that_is_no_header_value_is_a_configuration_error() {
    let _e = clean();
    let transport = Scripted::new(vec![]);
    let mut broken = config(&transport, "token");
    broken.auth_token = "line one\nline two".to_string();
    let target = http::new(broken).unwrap();
    let error = target.send(CancellationToken::new(), &payload(b"{}", 1), Duration::from_secs(5)).await.unwrap_err().to_string();
    assert!(error.starts_with("invalid configuration for 'http://logs.test/ingest'"), "{error}");
    assert!(transport.requests.lock().is_empty());
}

#[test]
fn a_target_needs_an_endpoint() {
    let _e = clean();
    let error = http::new(http::Config { enabled: true, name: "none".to_string(), ..Default::default() }).err().expect("no endpoint").to_string();
    assert_eq!(error, "the endpoint of a webhook target is not set");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cancelled_target_stays_closed_and_has_no_worker_to_start() {
    let _e = clean();
    let transport = Scripted::new(vec![]);
    let target = http::new(config(&transport, "closed")).unwrap();
    stop(&target).await;
    target.send(CancellationToken::new(), &payload(b"{}", 1), Duration::from_secs(5)).await.unwrap();
    assert!(!target.is_online(CancellationToken::new()), "a send that ends after Cancel does not reopen the target");
    let started = target.clone();
    tokio::task::spawn_blocking(move || started.start_queue_processor(CancellationToken::new(), true)).await.unwrap();
    target.deliver_entry(CancellationToken::new(), json!(1)).unwrap();
    assert_eq!(target.stats().queue_length, 0, "nothing is queued for a worker that does not exist");
}

#[test]
fn a_full_buffer_is_no_error_for_a_cancelled_caller() {
    let _e = clean();
    let transport = Scripted::new(vec![]);
    let mut small = config(&transport, "full");
    small.queue_size = 1;
    let target = http::new(small).unwrap();
    target.deliver_entry(CancellationToken::new(), json!(1)).unwrap();
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    target.deliver_entry(cancelled, json!(2)).unwrap();
    assert_eq!(target.stats().failed_messages, 0, "the entry of a caller that gave up is dropped quietly");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failing_batch_is_retried_until_the_limit_and_then_dropped_with_a_log_line() {
    let _e = clean();
    let transport = Scripted::new(vec![Answer::Fail("connection reset"), Answer::Fail("connection reset"), Answer::Status(200)]);
    let mut limited = config(&transport, "limit");
    let logged = recording(&mut limited);
    let target = http::new(limited).unwrap();
    target.initialize(&ctx()).await.unwrap();
    target.deliver_entry(CancellationToken::new(), json!({"n": 1})).unwrap();
    target.deliver_entry(CancellationToken::new(), json!({"n": 2})).unwrap();
    wait_for("the second entry to arrive", || transport.requests.lock().len() == 3);
    stop(&target).await;
    assert_eq!(transport.bodies(), ["{\"n\":1}\n", "{\"n\":1}\n", "{\"n\":2}\n"], "one retry, then the batch is given up and the next one goes out");
    let logged = logged.lock().clone();
    assert!(logged.len() >= 1 && logged[0].contains("unable to send audit/log entry(s) to 'minio-http-limit'"), "{logged:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn without_a_retry_limit_a_batch_is_sent_until_it_gets_through() {
    let _e = clean();
    let transport = Scripted::new(vec![Answer::Status(500), Answer::Status(500), Answer::Status(500)]);
    let mut unlimited = config(&transport, "forever");
    unlimited.max_retry = 0;
    unlimited.retry_intvl = Duration::ZERO;
    let target = http::new(unlimited).unwrap();
    target.initialize(&ctx()).await.unwrap();
    target.deliver_entry(CancellationToken::new(), json!({"n": 1})).unwrap();
    wait_for("the fourth attempt", || transport.requests.lock().len() == 4);
    wait_for("the target to be online", || target.is_online(CancellationToken::new()));
    stop(&target).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_busy_queue_gets_helper_workers_that_retire_when_it_is_short() {
    let _e = clean();
    let slow: Vec<Answer> = (0..4).map(|_| Answer::Slow(Duration::from_millis(150))).collect();
    let transport = Scripted::new(slow);
    let mut busy = config(&transport, "busy");
    busy.queue_size = 6;
    busy.idle_worker_lifetime = Duration::from_millis(100);
    let target = http::new(busy).unwrap();
    target.initialize(&ctx()).await.unwrap();
    for n in 0..6 {
        target.deliver_entry(CancellationToken::new(), json!({ "n": n })).unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    wait_for("every entry to be sent", || transport.requests.lock().len() == 6);
    tokio::time::sleep(Duration::from_millis(400)).await;
    stop(&target).await;
    let mut numbers: Vec<i64> = transport.bodies().iter().map(|body| serde_json::from_str::<Value>(body.trim()).unwrap()["n"].as_i64().unwrap()).collect();
    numbers.sort_unstable();
    assert_eq!(numbers, [0, 1, 2, 3, 4, 5]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn helper_workers_started_with_the_default_lifetime_stay_until_the_target_is_cancelled() {
    let _e = clean();
    let slow: Vec<Answer> = (0..4).map(|_| Answer::Slow(Duration::from_millis(150))).collect();
    let transport = Scripted::new(slow);
    let mut busy = config(&transport, "busy-default");
    busy.queue_size = 6;
    let target = http::new(busy).unwrap();
    target.initialize(&ctx()).await.unwrap();
    for n in 0..6 {
        target.deliver_entry(CancellationToken::new(), json!({ "n": n })).unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    wait_for("every entry to be sent", || transport.requests.lock().len() == 6);
    stop(&target).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn queued_entries_follow_a_re_configured_target_through_the_global_buffer() {
    let _e = clean();
    let transport = Scripted::new(vec![]);
    let old = http::new(config(&transport, "moved")).unwrap();
    let replacement = http::new(config(&transport, "moved")).unwrap();
    http::create_or_adjust_global_buffer(&old, &replacement);
    let name = "minio-http-moved";
    old.assign_migrate_target(replacement.clone());
    for n in 0..3 {
        old.deliver_entry(CancellationToken::new(), json!({ "queued": n })).unwrap();
    }
    stop(&old).await;
    assert_eq!(http::LOG_CH_BUFFERS.lock().get(name).unwrap().1.len(), 3, "what no worker took is handed to the global buffer");
    replacement.initialize(&ctx()).await.unwrap();
    wait_for("the replacement to send them", || transport.requests.lock().len() == 3);
    stop(&replacement).await;
    http::LOG_CH_BUFFERS.lock().remove(name);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_global_buffer_that_is_full_keeps_what_it_has_and_drops_the_rest() {
    let _e = clean();
    let transport = Scripted::new(vec![]);
    let mut small = config(&transport, "crowded");
    small.queue_size = 1;
    let old = http::new(small.clone()).unwrap();
    let replacement = http::new(small).unwrap();
    http::create_or_adjust_global_buffer(&old, &replacement);
    let name = "minio-http-crowded";
    let capacity = http::LOG_CH_BUFFERS.lock().get(name).unwrap().1.capacity().unwrap();
    for n in 0..capacity {
        http::LOG_CH_BUFFERS.lock().get(name).unwrap().0.send(json!({ "old": n })).unwrap();
    }
    old.deliver_entry(CancellationToken::new(), json!({"late": true})).unwrap();
    stop(&old).await;
    assert_eq!(http::LOG_CH_BUFFERS.lock().get(name).unwrap().1.len(), capacity);
    http::LOG_CH_BUFFERS.lock().remove(name);
}
