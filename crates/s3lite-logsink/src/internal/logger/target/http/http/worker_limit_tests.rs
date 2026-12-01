use super::super::{Config, new};
use crate::domain::kernel::roundtrip::{ReqBody, RoundTripper, empty_body};
use crate::pkg::net::parse_httpurl;
use ::http::{Request, Response};
use s3lite_ctx::Ctx;
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{Semaphore, mpsc};

struct ControlledDelivery {
    started: mpsc::UnboundedSender<()>,
    release: Semaphore,
}

#[async_trait::async_trait]
impl RoundTripper for ControlledDelivery {
    async fn round_trip_streaming(&self, _: Request<ReqBody>) -> anyhow::Result<Response<ReqBody>> {
        // Closing the semaphore switches to immediate replies while retiring the target.
        if self.started.send(()).is_ok() {
            if let Ok(permit) = self.release.acquire().await {
                permit.forget();
            }
        }
        Ok(Response::new(empty_body()))
    }
}

#[test]
fn queued_spares_count_toward_the_webhook_worker_limit() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .max_blocking_threads(1)
        .enable_all()
        .build()
        .unwrap();

    runtime.block_on(async {
        let (started, mut requests) = mpsc::unbounded_channel();
        let transport = Arc::new(ControlledDelivery {
            started,
            release: Semaphore::new(0),
        });
        let target = new(Config {
            enabled: true,
            name: "webhook-limited-blocking-pool".into(),
            endpoint: Some(parse_httpurl("https://logs.example/archive").unwrap()),
            queue_size: 4,
            batch_size: 1,
            http_timeout: Duration::from_secs(5),
            transport: Some(transport.clone()),
            ..Default::default()
        })
        .unwrap();
        let context = Ctx::background().child();
        target.initialize(&context).await.unwrap();
        *target.last_started.lock() = Instant::now() - Duration::from_millis(50);
        for index in 0..4 {
            target
                .deliver_entry(context.to_token(), json!({"sequence": index}))
                .unwrap();
        }

        let observed = tokio::time::timeout(Duration::from_secs(5), async {
            for index in 0..target.max_workers + 3 {
                requests
                    .recv()
                    .await
                    .ok_or_else(|| anyhow::anyhow!("the main worker stopped sending"))?;
                // Keep the main worker busy while queued spares cannot enter the blocking pool.
                target.deliver_entry(context.to_token(), json!({"sequence": index + 4}))?;
                tokio::time::sleep(Duration::from_millis(13)).await;
                transport.release.add_permits(1);
            }
            anyhow::Ok(target.tracker.len())
        })
        .await;
        transport.release.close();
        target.cancel();

        assert_eq!(observed.unwrap().unwrap(), target.max_workers as usize);
    });
}
