use super::Config;
use super::entry_value::new_with_connector;
use super::producer::AuditProducer;
use crate::pkg::net::parse_host;
use parking_lot::Mutex;
use s3lite_ctx::Ctx;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

struct PendingAudit {
    first: AtomicBool,
    started: Notify,
    release: CancellationToken,
    delivered: Mutex<Vec<Value>>,
}

#[async_trait::async_trait]
impl AuditProducer for PendingAudit {
    async fn send_unkeyed(&self, _topic: &str, payload: Vec<u8>) -> s3lite_kafka::Result<()> {
        if !self.first.swap(true, Ordering::SeqCst) {
            self.started.notify_one();
            self.release.cancelled().await;
        }
        self.delivered.lock().push(serde_json::from_slice(&payload).unwrap());
        Ok(())
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn kafka_cancel_drains_the_queued_audit_entry_after_the_send_already_in_progress() {
    let producer = Arc::new(PendingAudit {
        first: AtomicBool::new(false),
        started: Notify::new(),
        release: CancellationToken::new(),
        delivered: Mutex::default(),
    });
    let connector = producer.clone();
    let target = new_with_connector(
        Config {
            enabled: true,
            brokers: vec![parse_host("audit-kafka.example:9093").unwrap()],
            queue_size: 1,
            topic: "audit".into(),
            ..Default::default()
        },
        Box::new(move |_| Ok(connector.clone())),
    );
    let _release_if_interrupted = producer.release.clone().drop_guard();
    let ctx = Ctx::background();
    target.initialize(&ctx).await.unwrap();
    let first = json!({"event": "GetObject"});
    let queued = json!({"event": "DeleteObject"});
    target.deliver_entry(ctx.to_token(), first.clone()).unwrap();
    let send_started = tokio::time::timeout(Duration::from_secs(5), producer.started.notified()).await;
    let enqueued = target.deliver_entry(ctx.to_token(), queued.clone());

    let retiring = target.clone();
    let cancel = tokio::task::spawn_blocking(move || retiring.cancel());
    let cancellation_started = tokio::time::timeout(Duration::from_secs(5), async {
        while !target.tracker.is_closed() {
            tokio::task::yield_now().await;
        }
    })
    .await;
    producer.release.cancel();
    cancel.await.unwrap();

    send_started.expect("the worker should attempt the first delivery");
    enqueued.expect("the second entry should still fit in the queue");
    cancellation_started.expect("cancellation should close the tracker before waiting for the worker");
    assert_eq!(*producer.delivered.lock(), [first, queued]);
    assert_eq!(target.stats().failed_messages, 0);
}
