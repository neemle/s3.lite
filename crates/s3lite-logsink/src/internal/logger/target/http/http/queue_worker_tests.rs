use super::{QueueWorker, Step};
use super::super::{Config, LOG_CH_BUFFERS, LOG_CH_LOCK, create_or_adjust_global_buffer, new};
use crate::domain::kernel::roundtrip::{HttpRequest, HttpResponse, ReqBody, RoundTripper, empty_body};
use crate::pkg::net::parse_httpurl;
use ::http::{Request, Response, StatusCode};
use s3lite_ctx::Ctx;
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::{Notify, mpsc};
use tokio_util::sync::CancellationToken;

struct DeliverySignal(mpsc::UnboundedSender<()>);

#[async_trait::async_trait]
impl RoundTripper for DeliverySignal {
    async fn round_trip_streaming(&self, _request: Request<ReqBody>) -> anyhow::Result<Response<ReqBody>> {
        self.0.send(()).unwrap();
        Ok(Response::builder().status(StatusCode::NO_CONTENT).body(empty_body())?)
    }
}

#[tokio::test]
async fn a_queued_webhook_entry_is_counted_once_when_the_worker_delivers_it() {
    let (delivered, mut deliveries) = mpsc::unbounded_channel();
    let target = new(Config {
        enabled: true,
        endpoint: Some(parse_httpurl("https://logs.example/archive").unwrap()),
        queue_size: 8,
        transport: Some(Arc::new(DeliverySignal(delivered))),
        http_timeout: Duration::from_secs(5),
        ..Default::default()
    })
    .unwrap();
    let context = CancellationToken::new();
    let _cancel_on_exit = context.clone().drop_guard();

    target
        .deliver_entry(context.clone(), json!({"message": "one event"}))
        .unwrap();
    let worker_target = target.clone();
    let worker_context = context.clone();
    let worker = tokio::task::spawn_blocking(move || worker_target.start_queue_processor(worker_context, true));
    let delivery = tokio::time::timeout(Duration::from_secs(5), deliveries.recv()).await;
    context.cancel();
    worker.await.unwrap();

    assert_eq!(delivery.unwrap(), Some(()));
    assert_eq!(target.stats().total_messages, 1);
}

#[derive(Default)]
struct StalledDelivery(Notify);

#[async_trait::async_trait]
impl RoundTripper for StalledDelivery {
    async fn round_trip_streaming(&self, _request: Request<ReqBody>) -> anyhow::Result<Response<ReqBody>> {
        self.0.notify_one();
        std::future::pending().await
    }
}

#[derive(Default)]
struct StalledFirstDelivery {
    first_attempt: AtomicBool,
    started: Notify,
    delivered: Mutex<Vec<Value>>,
}

#[async_trait::async_trait]
impl RoundTripper for StalledFirstDelivery {
    async fn round_trip_streaming(&self, _request: Request<ReqBody>) -> anyhow::Result<Response<ReqBody>> {
        unreachable!("the webhook sends a buffered request")
    }

    async fn round_trip(&self, request: HttpRequest) -> anyhow::Result<HttpResponse> {
        if !self.first_attempt.swap(true, Ordering::SeqCst) {
            self.started.notify_one();
            return std::future::pending().await;
        }
        for entry in serde_json::Deserializer::from_slice(request.body()).into_iter::<Value>() {
            self.delivered.lock().push(entry?);
        }
        Ok(Response::new(bytes::Bytes::new()))
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shutting_down_a_memory_webhook_flushes_its_interrupted_and_queued_entries() {
    let transport = Arc::new(StalledFirstDelivery::default());
    let target = new(Config {
        enabled: true,
        name: "shutdown-memory-webhook".into(),
        endpoint: Some(parse_httpurl("https://logs.example/archive").unwrap()),
        queue_size: 2,
        batch_size: 1,
        transport: Some(transport.clone()),
        http_timeout: Duration::from_secs(5),
        ..Default::default()
    }).unwrap();
    let ctx = Ctx::background().child();
    let _cancel_on_exit = ctx.to_token().drop_guard();
    target.initialize(&ctx).await.unwrap();
    let interrupted = json!({"message": "already in flight"});
    let queued = json!({"message": "still in the queue"});
    target.deliver_entry(ctx.to_token(), interrupted.clone()).unwrap();
    tokio::time::timeout(Duration::from_secs(5), transport.started.notified()).await.unwrap();
    target.deliver_entry(ctx.to_token(), queued.clone()).unwrap();

    target.cancel();

    assert_eq!(*transport.delivered.lock(), [interrupted, queued]);
    assert_eq!(target.stats().queue_length, 0);
}

#[test]
fn shutting_down_a_webhook_accounts_for_a_worker_waiting_in_the_blocking_pool() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .max_blocking_threads(1)
        .enable_all()
        .build().unwrap();
    let (release_slot, held_slot) = std::sync::mpsc::channel();
    let (slot_started, slot_ready) = std::sync::mpsc::channel();
    let blocker = runtime.spawn_blocking(move || {
        slot_started.send(()).unwrap();
        let _ = held_slot.recv();
    });
    slot_ready.recv_timeout(Duration::from_secs(5)).unwrap();
    let (delivered, mut deliveries) = mpsc::unbounded_channel();
    let target = new(Config {
        enabled: true,
        name: "shutdown-scheduled-webhook".into(),
        endpoint: Some(parse_httpurl("https://logs.example/archive").unwrap()),
        queue_size: 2,
        transport: Some(Arc::new(DeliverySignal(delivered))),
        http_timeout: Duration::from_secs(5),
        ..Default::default()
    }).unwrap();
    let ctx = Ctx::background();
    runtime.block_on(target.initialize(&ctx)).unwrap();
    target.deliver_entry(ctx.to_token(), json!({"message": "accepted before startup"})).unwrap();
    let registered = !target.tracker.is_empty();
    let queue_context = target.store_ctx_cancel.lock().clone().unwrap();
    let cancel = std::thread::spawn(move || target.cancel());
    runtime.block_on(async { tokio::time::timeout(Duration::from_secs(5), queue_context.cancelled()).await.unwrap() });
    release_slot.send(()).unwrap();
    runtime.block_on(blocker).unwrap();
    cancel.join().unwrap();

    assert!(registered, "shutdown must account for a scheduled worker");
    assert!(deliveries.try_recv().is_ok(), "shutdown must deliver the accepted entry");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn replacing_a_memory_webhook_hands_the_interrupted_batch_to_its_replacement() {
    let stalled = Arc::new(StalledDelivery::default());
    let config = Config {
        enabled: true,
        name: "interrupted-memory-webhook".into(),
        endpoint: Some(parse_httpurl("https://logs.example/archive").unwrap()),
        queue_size: 2,
        batch_size: 1,
        transport: Some(stalled.clone()),
        http_timeout: Duration::from_secs(30),
        ..Default::default()
    };
    let old = new(config.clone()).unwrap();
    let replacement = new(config).unwrap();
    let ctx = Ctx::background().child();
    let _cancel_on_exit = ctx.to_token().drop_guard();
    old.initialize(&ctx).await.unwrap();
    let interrupted = json!({"message": "send in progress"});
    let queued = json!({"message": "waiting for the worker"});
    old.deliver_entry(ctx.to_token(), interrupted.clone()).unwrap();
    tokio::time::timeout(Duration::from_secs(5), stalled.0.notified()).await.unwrap();
    old.deliver_entry(ctx.to_token(), queued.clone()).unwrap();

    old.assign_migrate_target(replacement.clone());
    create_or_adjust_global_buffer(&old, &replacement);
    old.cancel();

    let (_, migrated) = {
        let _lock = LOG_CH_LOCK.lock();
        LOG_CH_BUFFERS.lock().remove(&replacement.name()).unwrap()
    };
    assert_eq!(migrated.try_iter().collect::<Vec<_>>(), [interrupted, queued]);
}

#[test]
fn batch_waits_for_more_entries_or_the_flush_tick() {
    let target = new(Config {
        enabled: true,
        name: "timed-webhook-batch".into(),
        endpoint: Some(parse_httpurl("https://logs.example/archive").unwrap()),
        queue_size: 8,
        batch_size: 2,
        ..Default::default()
    }).unwrap();
    let context = CancellationToken::new();
    let (_, queue) = target.log_ch.read().clone().unwrap();
    let mut worker = QueueWorker::new(&target, context.clone(), true, queue);
    let (flush_tick, ticker) = crossbeam_channel::bounded(1);
    let (poll_tick, poller) = crossbeam_channel::bounded(1);
    worker.ticker = ticker;
    worker.ctx_poll = poller;

    flush_tick.send(Instant::now()).unwrap();
    assert!(matches!(worker.collect(), Step::Wait));
    poll_tick.send(Instant::now()).unwrap();
    assert!(matches!(worker.collect(), Step::Wait));
    let entry = json!({"message": "first event in a batch"});
    target.deliver_entry(context.clone(), entry.clone()).unwrap();
    assert!(matches!(worker.collect(), Step::Wait));
    assert_eq!(worker.entries, [entry]);

    worker.last_batch_process -= Duration::from_secs(1);
    flush_tick.send(Instant::now()).unwrap();
    assert!(matches!(worker.collect(), Step::Flush));
}

#[derive(Default)]
struct RetryDelivery {
    attempts: AtomicUsize,
    fail_through: usize,
}

#[async_trait::async_trait]
impl RoundTripper for RetryDelivery {
    async fn round_trip_streaming(&self, _: Request<ReqBody>) -> anyhow::Result<Response<ReqBody>> {
        let attempt = self.attempts.fetch_add(1, Ordering::SeqCst) + 1;
        let status = if attempt <= self.fail_through { StatusCode::SERVICE_UNAVAILABLE } else { StatusCode::NO_CONTENT };
        Ok(Response::builder().status(status).body(empty_body())?)
    }
}

#[tokio::test]
async fn webhook_retry_respects_the_configured_limit_and_recovers_without_a_limit() {
    for (max_retry, fail_through, expected_attempts, expected_failures) in [(1, 3, 2, 2), (0, 2, 3, 2)] {
        let transport = Arc::new(RetryDelivery { fail_through, ..Default::default() });
        let errors = Arc::new(Mutex::new(Vec::new()));
        let callback_errors = errors.clone();
        let target = new(Config {
            enabled: true,
            name: "retry-webhook".into(),
            endpoint: Some(parse_httpurl("https://logs.example/archive").unwrap()),
            transport: Some(transport.clone()),
            queue_size: 8,
            max_retry,
            retry_intvl: Duration::from_millis(1),
            http_timeout: Duration::from_secs(5),
            log_once_if: Some(Arc::new(move |_, error, _| callback_errors.lock().push(error.to_string()))),
            ..Default::default()
        }).unwrap();
        let (_, queue) = target.log_ch.read().clone().unwrap();
        let mut worker = QueueWorker::new(&target, CancellationToken::new(), true, queue);
        worker.accept(json!({"event": "DeleteObject"}));

        assert!(worker.send_with_retries());

        assert_eq!(transport.attempts.load(Ordering::SeqCst), expected_attempts);
        assert_eq!(errors.lock().len(), expected_failures);
        assert!(errors.lock().iter().all(|error| error.contains("503 Service Unavailable")));
        assert_eq!(target.stats().failed_messages, expected_failures as i64);
    }
}

#[tokio::test]
async fn shutdown_reports_a_failed_final_attempt_without_reentering_the_live_retry_loop() {
    let transport = Arc::new(RetryDelivery { fail_through: usize::MAX, ..Default::default() });
    let context = CancellationToken::new();
    let target = new(Config {
        enabled: true,
        name: "unreachable-shutdown-webhook".into(),
        endpoint: Some(parse_httpurl("https://logs.example/archive").unwrap()),
        transport: Some(transport.clone()),
        queue_size: 8,
        http_timeout: Duration::from_secs(5),
        ..Default::default()
    }).unwrap();
    let (_, queue) = target.log_ch.read().clone().unwrap();
    let mut worker = QueueWorker::new(&target, context.clone(), false, queue);
    worker.accept(json!({"event": "DeleteObject"}));
    context.cancel();
    target.cancel();

    worker.hand_over_pending();

    assert_eq!(transport.attempts.load(Ordering::SeqCst), 1);
    assert_eq!(target.stats().failed_messages, 1);
}

#[tokio::test]
async fn a_busy_main_worker_starts_a_spare_that_retires_once_the_queue_is_drained() {
    let (delivered, mut deliveries) = mpsc::unbounded_channel();
    let target = new(Config {
        enabled: true,
        name: "busy-webhook".into(),
        endpoint: Some(parse_httpurl("https://logs.example/archive").unwrap()),
        queue_size: 2,
        batch_size: 1,
        idle_worker_lifetime: Duration::from_nanos(1),
        transport: Some(Arc::new(DeliverySignal(delivered))),
        http_timeout: Duration::from_secs(5),
        ..Default::default()
    }).unwrap();
    let context = CancellationToken::new();
    let _cancel_on_exit = context.clone().drop_guard();
    let (_, queue) = target.log_ch.read().clone().unwrap();
    let worker = QueueWorker::new(&target, context.clone(), true, queue);
    for index in 0..2 {
        target.deliver_entry(context.clone(), json!({"sequence": index})).unwrap();
    }
    *target.last_started.lock() = Instant::now() - Duration::from_millis(50);

    worker.maybe_spawn_worker();

    let processed = tokio::time::timeout(Duration::from_secs(5), async {
        for _ in 0..2 {
            assert_eq!(deliveries.recv().await, Some(()));
        }
        while !target.tracker.is_empty() {
            tokio::task::yield_now().await;
        }
    }).await;
    context.cancel();
    target.cancel();
    processed.unwrap();
    assert_eq!(target.stats().total_messages, 2);
}

#[test]
fn a_spare_worker_hands_over_its_batch_and_leaves_the_queue_for_the_main_worker() {
    let config = Config {
        enabled: true,
        name: "spare-webhook-replacement".into(),
        endpoint: Some(parse_httpurl("https://logs.example/archive").unwrap()),
        queue_size: 2,
        ..Default::default()
    };
    let old = new(config.clone()).unwrap();
    let replacement = new(config).unwrap();
    old.assign_migrate_target(replacement.clone());
    create_or_adjust_global_buffer(&old, &replacement);
    let existing = json!({"event": "GetObject"});
    {
        let _guard = LOG_CH_LOCK.lock();
        LOG_CH_BUFFERS.lock()[&replacement.name()].0.try_send(existing.clone()).unwrap();
    }
    let (_, local_queue) = old.log_ch.read().clone().unwrap();
    let context = CancellationToken::new();
    let mut spare = QueueWorker::new(&old, context.clone(), false, local_queue.clone());
    let found_migration_work = spare.must_keep_collecting();
    let interrupted = json!({"event": "DeleteObject"});
    spare.accept(interrupted.clone());
    let queued = json!({"event": "PutObject"});
    old.deliver_entry(context.clone(), queued.clone()).unwrap();
    context.cancel();

    spare.hand_over_pending();

    let (_, migrated) = {
        let _guard = LOG_CH_LOCK.lock();
        LOG_CH_BUFFERS.lock().remove(&replacement.name()).unwrap()
    };
    assert!(found_migration_work);
    assert_eq!(migrated.try_iter().collect::<Vec<_>>(), [existing, interrupted]);
    assert_eq!(local_queue.try_iter().collect::<Vec<_>>(), [queued]);
}
