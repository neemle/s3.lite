use super::super::{Config, new};
use crate::domain::kernel::roundtrip::{ReqBody, RoundTripper, empty_body};
use crate::pkg::net::parse_httpurl;
use ::http::{Request, Response, StatusCode};
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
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
