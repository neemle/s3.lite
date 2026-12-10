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

#[path = "queue_worker_tests/webhook_worker_delivery.rs"]
mod webhook_worker_delivery;
#[path = "queue_worker_tests/webhook_retry_and_spare_workers.rs"]
mod webhook_retry_and_spare_workers;

struct DeliverySignal(mpsc::UnboundedSender<()>);

#[async_trait::async_trait]
impl RoundTripper for DeliverySignal {
    async fn round_trip_streaming(&self, _request: Request<ReqBody>) -> anyhow::Result<Response<ReqBody>> {
        self.0.send(()).unwrap();
        Ok(Response::builder().status(StatusCode::NO_CONTENT).body(empty_body())?)
    }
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
