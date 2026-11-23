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
use crate::http_faults::target_that::{config, recording, stop};

#[test]
fn a_global_buffer_grows_with_the_queue_of_the_next_target_and_keeps_what_it_holds() {
    let _e = clean();
    let transport = Scripted::new(vec![]);
    let mut first = config(&transport, "grow");
    first.queue_size = 2;
    let mut bigger = config(&transport, "grow");
    bigger.queue_size = 10;
    let (small_target, big_target) = (http::new(first).unwrap(), http::new(bigger).unwrap());
    let name = "minio-http-grow";
    http::create_or_adjust_global_buffer(&small_target, &big_target);
    assert_eq!(http::LOG_CH_BUFFERS.lock().get(name).unwrap().1.capacity(), Some(2 + 16));
    http::LOG_CH_BUFFERS.lock().get(name).unwrap().0.send(json!(1)).unwrap();
    http::create_or_adjust_global_buffer(&big_target, &small_target);
    let buffers = http::LOG_CH_BUFFERS.lock();
    let grown = buffers.get(name).unwrap();
    assert_eq!((grown.1.capacity(), grown.1.len()), (Some(10 + 16 + 1), 1), "the entry survived the move to the bigger buffer");
    drop(buffers);
    http::create_or_adjust_global_buffer(&small_target, &big_target);
    assert_eq!(http::LOG_CH_BUFFERS.lock().get(name).unwrap().1.capacity(), Some(10 + 16 + 1), "a smaller queue does not shrink it");
    http::LOG_CH_BUFFERS.lock().remove(name);
}

fn stored_key(name: &str) -> s3lite_logger::internal::store::Key {
    s3lite_logger::internal::store::Key { name: name.to_string(), extension: http::HTTP_LOGGER_EXTENSION.to_string(), item_count: 1, compress: false }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stored_entries_are_replayed_in_batches_and_a_failure_keeps_them() {
    let _e = clean();
    let directory = std::env::temp_dir().join(format!("s3lite-logsink-faults-{}", std::process::id()));
    let transport = Scripted::new(vec![Answer::Status(500), Answer::Status(200)]);
    let mut queued = config(&transport, "stored");
    queued.queue_dir = directory.to_string_lossy().to_string();
    let target = http::new(queued).unwrap();
    target.initialize(&ctx()).await.unwrap();
    // cancelled at once: the test replays by hand, and a worker or the replay task would race it
    stop(&target).await;
    let store_dir = directory.join("minio-http-stored");
    std::fs::write(store_dir.join("2:batch.http.log"), b"{\"a\":1}\n{\"a\":2}\n").unwrap();
    std::fs::write(store_dir.join("odd:name.http.log"), b"{}").unwrap();
    std::fs::create_dir(store_dir.join("unreadable.http.log")).unwrap();
    assert!(target.send_from_store(stored_key("gone")).is_ok(), "an entry that is gone was sent already");
    assert!(target.send_from_store(stored_key("unreadable")).is_err(), "an entry that cannot be read is an error");
    assert!(target.send_from_store(stored_key("odd:name")).is_err(), "a batch name without a count is an error");
    let batch = s3lite_logger::internal::store::Key { name: "2:batch".to_string(), extension: http::HTTP_LOGGER_EXTENSION.to_string(), item_count: 1, compress: false };
    assert!(target.send_from_store(batch.clone()).is_err(), "the endpoint refuses the first time");
    assert!(store_dir.join("2:batch.http.log").exists(), "a refused batch stays stored");
    target.send_from_store(batch).unwrap();
    assert!(!store_dir.join("2:batch.http.log").exists());
    let counted = transport.requests.lock().iter().map(|request| request.headers().get("x-minio-webhook-payload-count").and_then(|value| value.to_str().ok()).map(str::to_string)).collect::<Vec<_>>();
    assert_eq!(counted, [Some("2".to_string()), Some("2".to_string())], "the count of a batch is the number before the colon");
    let _ = std::fs::remove_dir_all(&directory);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_log_sink_interface_forwards_to_the_target() {
    let _e = clean();
    let transport = Scripted::new(vec![]);
    let target = http::new(config(&transport, "iface")).unwrap();
    let sink: Arc<dyn LogSink> = target.clone();
    assert_eq!((sink.string().as_str(), sink.endpoint().as_str()), ("iface", "http://logs.test/ingest"));
    assert_eq!(sink.stats().queue_length, 0);
    assert!(!sink.is_online(&ctx()));
    sink.initialize(&ctx()).await.unwrap();
    sink.deliver_entry(&ctx(), &json!({"raw": true})).unwrap();
    assert!(sink.deliver_entry(&ctx(), &"neither a value nor an entry").is_err());
    wait_for("the raw value", || transport.bodies().iter().any(|body| body.contains("\"raw\":true")));
    wait_for("the target to be online", || sink.is_online(&ctx()));
    assert!(sink.as_any().downcast_ref::<http::Target>().is_some());
    sink.deliver_entry(&ctx(), &s3lite_admin_types::logger::audit::Entry::default()).unwrap();
    sink.deliver_entry(&ctx(), &s3lite_admin_types::logger::log::Entry::default()).unwrap();
    let by_name: Arc<dyn s3lite_logger::internal::store::Target> = target.clone();
    assert_eq!(by_name.name(), "minio-http-iface");
    sink.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_replay_that_fails_is_logged_through_the_callback_of_the_configuration_when_there_is_one() {
    let _e = clean();
    let directory = std::env::temp_dir().join(format!("s3lite-logsink-replay-log-{}", std::process::id()));
    let transport = Scripted::new((0..8).map(|_| Answer::Status(500)).collect());
    let mut with_callback = config(&transport, "with-callback");
    with_callback.queue_dir = directory.to_string_lossy().to_string();
    let logged = recording(&mut with_callback);
    let silent_transport = Scripted::new((0..8).map(|_| Answer::Status(500)).collect());
    let mut without_callback = config(&silent_transport, "without-callback");
    without_callback.queue_dir = directory.to_string_lossy().to_string();
    let (loud, silent) = (http::new(with_callback).unwrap(), http::new(without_callback).unwrap());
    loud.initialize(&ctx()).await.unwrap();
    silent.initialize(&ctx()).await.unwrap();
    loud.deliver_entry(CancellationToken::new(), json!({"n": 1})).unwrap();
    silent.deliver_entry(CancellationToken::new(), json!({"n": 1})).unwrap();
    wait_for("the replay of the stored entry to be logged", || logged.lock().iter().any(|line| line.contains("unable to send log entry to 'minio-http-with-callback'")));
    wait_for("the silent target to try", || !silent_transport.requests.lock().is_empty());
    stop(&loud).await;
    stop(&silent).await;
    let _ = std::fs::remove_dir_all(&directory);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_batch_that_is_still_being_collected_is_given_to_the_global_buffer_when_the_worker_stops() {
    let _e = clean();
    let directory = std::env::temp_dir().join(format!("s3lite-logsink-collecting-{}", std::process::id()));
    let transport = Scripted::new(vec![]);
    let mut queued = config(&transport, "collecting");
    queued.queue_dir = directory.to_string_lossy().to_string();
    queued.queue_size = 8;
    queued.batch_size = 5;
    let (target, other) = (http::new(queued.clone()).unwrap(), http::new(queued).unwrap());
    http::create_or_adjust_global_buffer(&target, &other);
    target.initialize(&ctx()).await.unwrap();
    for n in 0..3 {
        target.deliver_entry(CancellationToken::new(), json!({ "n": n })).unwrap();
    }
    wait_for("the worker to take the entries", || target.stats().queue_length == 0);
    stop(&target).await;
    let name = "minio-http-collecting";
    assert_eq!(http::LOG_CH_BUFFERS.lock().get(name).unwrap().1.len(), 3, "the entries of the unfinished batch are not lost");
    http::LOG_CH_BUFFERS.lock().remove(name);
    let _ = std::fs::remove_dir_all(&directory);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_queue_behind_a_hanging_request_is_given_to_the_global_buffer_when_the_main_worker_stops() {
    let _e = clean();
    let transport = Scripted::new(vec![Answer::Hang]);
    let mut slow = config(&transport, "behind");
    slow.queue_size = 8;
    let (target, other) = (http::new(slow.clone()).unwrap(), http::new(slow).unwrap());
    http::create_or_adjust_global_buffer(&target, &other);
    target.initialize(&ctx()).await.unwrap();
    target.deliver_entry(CancellationToken::new(), json!({"n": 0})).unwrap();
    wait_for("the first request to hang", || !transport.requests.lock().is_empty());
    for n in 1..5 {
        target.deliver_entry(CancellationToken::new(), json!({ "n": n })).unwrap();
    }
    stop(&target).await;
    let name = "minio-http-behind";
    assert_eq!(http::LOG_CH_BUFFERS.lock().get(name).unwrap().1.len(), 4);
    http::LOG_CH_BUFFERS.lock().remove(name);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helper_worker_hands_what_it_holds_over_when_it_is_stopped() {
    let _e = clean();
    let transport = Scripted::new((0..4).map(|_| Answer::Slow(Duration::from_millis(100))).chain([Answer::Hang, Answer::Hang, Answer::Hang]).collect());
    let mut busy = config(&transport, "helpers");
    busy.queue_size = 6;
    let target = http::new(busy.clone()).unwrap();
    let other = http::new(busy).unwrap();
    http::create_or_adjust_global_buffer(&target, &other);
    target.initialize(&ctx()).await.unwrap();
    for n in 0..6 {
        target.deliver_entry(CancellationToken::new(), json!({ "n": n })).unwrap();
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    wait_for("the helper to hang on its request", || transport.requests.lock().len() >= 3);
    stop(&target).await;
    http::LOG_CH_BUFFERS.lock().remove("minio-http-helpers");
}
