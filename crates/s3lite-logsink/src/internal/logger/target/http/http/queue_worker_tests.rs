use super::super::{Config, LOG_CH_BUFFERS, LOG_CH_LOCK, create_or_adjust_global_buffer, new};
use crate::domain::kernel::roundtrip::{ReqBody, RoundTripper, empty_body};
use crate::pkg::net::parse_httpurl;
use ::http::{Request, Response, StatusCode};
use s3lite_ctx::Ctx;
use serde_json::json;
use std::sync::Arc;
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
