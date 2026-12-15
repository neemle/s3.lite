//! What a helper worker does when it is stopped, and the replay of a stored batch whose count is part of its key.
use crate::common::{clean, ctx};
use s3lite_logsink::internal::logger::target::http;
use serde_json::json;
use tokio_util::sync::CancellationToken;
use crate::http_faults::answer::Answer;
use crate::http_faults::scripted::Scripted;
use crate::http_faults::target_that::{config, stop};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stopped_helper_worker_hands_the_global_buffer_nothing_of_a_memory_queue_batch() {
    let _e = clean();
    let transport = Scripted::new(vec![]);
    let mut batching = config(&transport, "helper");
    batching.batch_size = 5;
    let (target, other) = (http::new(batching.clone()).unwrap(), http::new(batching).unwrap());
    http::create_or_adjust_global_buffer(&target, &other);
    target.deliver_entry(CancellationToken::new(), json!({"n": 0})).unwrap();
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    let helper = target.clone();

    tokio::task::spawn_blocking(move || helper.start_queue_processor(cancelled, false)).await.unwrap();

    let name = "s3lite-http-helper";
    assert_eq!(http::LOG_CH_BUFFERS.lock().get(name).unwrap().1.len(), 0, "the reference keeps the entries of a directory queue only: the batch of a memory queue in flight is dropped");
    assert_eq!(target.stats().queue_length, 0);
    assert!(transport.requests.lock().is_empty(), "an unfinished batch is not sent");
    http::LOG_CH_BUFFERS.lock().remove(name);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stored_batch_takes_its_count_from_the_key() {
    let _e = clean();
    let directory = std::env::temp_dir().join(format!("s3lite-logsink-counted-{}", std::process::id()));
    let transport = Scripted::new(vec![Answer::Status(200)]);
    let mut queued = config(&transport, "counted");
    queued.queue_dir = directory.to_string_lossy().to_string();
    let target = http::new(queued).unwrap();
    target.initialize(&ctx()).await.unwrap();
    // cancelled at once: the test replays by hand, and a worker or the replay task would race it
    stop(&target).await;
    let stored = directory.join("s3lite-http-counted").join("2:batch.http.log");
    std::fs::write(&stored, b"{\"a\":1}\n{\"a\":2}\n").unwrap();
    let key = s3lite_logger::internal::store::Key { name: "batch".to_string(), extension: http::HTTP_LOGGER_EXTENSION.to_string(), item_count: 2, compress: false };

    target.send_from_store(key).unwrap();

    assert_eq!(transport.requests.lock().len(), 1);
    assert!(!stored.exists(), "a delivered batch leaves the store");
    let _ = std::fs::remove_dir_all(&directory);
}
