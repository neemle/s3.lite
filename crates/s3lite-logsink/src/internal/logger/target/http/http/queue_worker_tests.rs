use super::super::{Config, LOG_CH_BUFFERS, LOG_CH_LOCK, create_or_adjust_global_buffer, new};
use crate::domain::kernel::roundtrip::{HttpRequest, HttpResponse, ReqBody, RoundTripper, empty_body};
use crate::pkg::net::parse_httpurl;
use ::http::{Request, Response, StatusCode};
use s3lite_ctx::Ctx;
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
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
