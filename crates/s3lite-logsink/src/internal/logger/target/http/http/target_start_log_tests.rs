use super::super::{Config, HTTP_LOGGER_EXTENSION, LOG_CH_BUFFERS, LOG_CH_LOCK, create_or_adjust_global_buffer, new};
use crate::domain::kernel::roundtrip::{ReqBody, RoundTripper, empty_body};
use crate::internal::store::{self, Key, Store};
use crate::pkg::net::parse_httpurl;
use ::http::{Request, Response};
use parking_lot::Mutex;
use s3lite_ctx::Ctx;
use serde_json::{Value, json};
use std::io;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

struct ReplayBatch {
    key: Key,
    read: Vec<u8>,
    deleted: Mutex<Vec<Key>>,
}

impl Store<Value> for ReplayBatch {
    fn put(&self, _item: Value) -> anyhow::Result<Key> {
        unreachable!("replay reads existing items")
    }

    fn put_multiple(&self, _items: Vec<Value>) -> anyhow::Result<Key> {
        unreachable!("replay reads existing items")
    }

    fn get_value(&self, _key: &Key) -> anyhow::Result<Value> {
        unreachable!("webhook replay sends raw bytes")
    }

    fn get_multiple(&self, _key: &Key) -> anyhow::Result<Vec<Value>> {
        unreachable!("webhook replay sends raw bytes")
    }

    fn get_raw(&self, key: &Key) -> anyhow::Result<Vec<u8>> {
        if key != &self.key || self.deleted.lock().contains(key) {
            return Err(io::Error::from(io::ErrorKind::NotFound).into());
        }
        Ok(self.read.clone())
    }

    fn length(&self) -> i32 {
        i32::from(self.deleted.lock().is_empty())
    }

    fn list_all(&self) -> Vec<Key> {
        if self.deleted.lock().is_empty() {
            vec![self.key.clone()]
        } else {
            Vec::new()
        }
    }

    fn delete_key(&self, key: &Key) -> anyhow::Result<()> {
        self.deleted.lock().push(key.clone());
        Ok(())
    }

    fn open(&self) -> anyhow::Result<()> {
        Ok(())
    }
}

#[derive(Default)]
struct WebhookRequests(Mutex<Vec<String>>);

#[async_trait::async_trait]
impl RoundTripper for WebhookRequests {
    async fn round_trip_streaming(&self, request: Request<ReqBody>) -> anyhow::Result<Response<ReqBody>> {
        let count = request.headers()["x-s3lite-webhook-payload-count"].to_str()?;
        self.0.lock().push(count.to_string());
        Ok(Response::new(empty_body()))
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn webhook_replay_sends_the_count_from_the_persisted_batch_key() {
    let stored_key = Key {
        name: "2c23ae75-4452-4a98-a09c-e565fd591193".into(),
        extension: HTTP_LOGGER_EXTENSION.into(),
        item_count: 2,
        compress: true,
    };
    let replay_key = store::parse_key(&stored_key.string());
    let backlog = Arc::new(ReplayBatch {
        key: replay_key.clone(),
        read: b"{\"message\":\"first\"}\n{\"message\":\"second\"}\n".to_vec(),
        deleted: Mutex::default(),
    });
    let transport = Arc::new(WebhookRequests::default());
    let target = new(Config {
        enabled: true,
        endpoint: Some(parse_httpurl("https://logs.example/archive").unwrap()),
        queue_size: 8,
        batch_size: 2,
        transport: Some(transport.clone()),
        http_timeout: Duration::from_secs(5),
        ..Default::default()
    })
    .unwrap();
    *target.store.write() = Some(backlog.clone());

    let store: &dyn store::Target = target.as_ref();
    assert_eq!(store.name(), "s3lite-http-");
    store.send_from_store(replay_key.clone()).unwrap();
    store.send_from_store(replay_key.clone()).unwrap();

    assert_eq!(*transport.0.lock(), ["2"]);
    assert_eq!(*backlog.deleted.lock(), [replay_key]);
}

#[tokio::test]
async fn webhook_replays_single_entries_and_preserves_entries_with_invalid_batch_names() {
    let key = Key { name: "stored-event".into(), item_count: 1, ..Default::default() };
    let backlog = Arc::new(ReplayBatch {
        key: key.clone(),
        read: br#"{"message":"retry"}"#.to_vec(),
        deleted: Mutex::default(),
    });
    let transport = Arc::new(WebhookRequests::default());
    let target = new(Config {
        enabled: true,
        endpoint: Some(parse_httpurl("https://logs.example/archive").unwrap()),
        queue_size: 8,
        transport: Some(transport.clone()),
        http_timeout: Duration::from_secs(5),
        ..Default::default()
    }).unwrap();
    *target.store.write() = Some(backlog.clone());
    let logger: &dyn crate::internal::logger::Target = target.as_ref();
    assert_eq!(logger.endpoint(), "https://logs.example/archive");

    target.send_from_store(key.clone()).unwrap();

    assert_eq!(*transport.0.lock(), ["1"]);
    assert_eq!(*backlog.deleted.lock(), [key]);

    let malformed = store::parse_key("invalid:stored-event.http.log");
    let unreadable_batch = Arc::new(ReplayBatch {
        key: malformed.clone(),
        read: backlog.read.clone(),
        deleted: Mutex::default(),
    });
    *target.store.write() = Some(unreadable_batch.clone());
    let error = target.send_from_store(malformed).unwrap_err();
    assert!(error.downcast_ref::<std::num::ParseIntError>().is_some());
    assert_eq!(*transport.0.lock(), ["1"]);
    assert!(unreadable_batch.deleted.lock().is_empty());
}

#[test]
fn full_webhook_queue_reports_live_drops_and_ignores_cancelled_requests() {
    let target = new(Config {
        enabled: true,
        endpoint: Some(parse_httpurl("https://logs.example/archive").unwrap()),
        queue_size: 1,
        ..Default::default()
    }).unwrap();
    let context = CancellationToken::new();
    let queued = json!({"event": "GetObject"});
    target.deliver_entry(context.clone(), queued.clone()).unwrap();
    let error = target.deliver_entry(context.clone(), json!({"event": "PutObject"})).unwrap_err();
    context.cancel();
    target.deliver_entry(context, json!({"event": "DeleteObject"})).unwrap();

    assert_eq!(error.to_string(), "log buffer full");
    assert_eq!(target.stats().failed_messages, 1);
    let queue = target.log_ch.read();
    assert_eq!(queue.as_ref().unwrap().1.try_recv().unwrap(), queued);
}

#[test]
fn a_retired_webhook_forwards_entries_when_it_has_a_replacement() {
    let config = Config {
        enabled: true,
        name: "replaced-webhook-admission".into(),
        endpoint: Some(parse_httpurl("https://logs.example/archive").unwrap()),
        queue_size: 1,
        ..Default::default()
    };
    let old = new(config.clone()).unwrap();
    let replacement = new(config).unwrap();
    old.assign_migrate_target(replacement.clone());
    old.cancel();
    old.start_queue_processor(CancellationToken::new(), true);
    let logger: &dyn crate::internal::logger::Target = old.as_ref();
    let ctx = Ctx::background();
    let first = json!({"event": "GetObject"});
    assert_eq!(logger.deliver_entry(&ctx, &"unsupported entry").unwrap_err().to_string(), "unexpected log entry structure");
    logger.deliver_entry(&ctx, &first).unwrap();
    assert_eq!(replacement.stats().queue_length, 1);

    replacement.cancel();
    logger.deliver_entry(&ctx, &json!({"event": "DeleteObject"})).unwrap();

    assert_eq!(old.stats().queue_length, 0);
    assert_eq!(replacement.stats().queue_length, 0);
}

#[tokio::test]
async fn retirement_returns_when_pending_replacements_fill_the_shared_handover_buffer() {
    let config = Config {
        enabled: true,
        name: "offline-webhook-replacements".into(),
        endpoint: Some(parse_httpurl("https://logs.example/archive").unwrap()),
        queue_dir: std::env::current_exe().unwrap().to_str().unwrap().into(),
        queue_size: 1,
        batch_size: 1,
        ..Default::default()
    };
    let context = Ctx::background();
    let mut targets = vec![new(config.clone()).unwrap()];
    let capacity = config.queue_size + config.batch_size * targets[0].max_workers as isize;
    let pending_entries: Vec<_> = (0..=capacity).map(|sequence| json!({"sequence": sequence})).collect();
    // Each update can publish a target whose disk store could not open. Retirements run asynchronously.
    for entry in &pending_entries {
        let old = targets.last().unwrap();
        assert!(old.initialize(&context).await.is_err());
        old.deliver_entry(context.to_token(), entry.clone()).unwrap();
        let replacement = new(config.clone()).unwrap();
        old.assign_migrate_target(replacement.clone());
        create_or_adjust_global_buffer(old, &replacement);
        targets.push(replacement);
    }

    for old in &targets[..pending_entries.len()] {
        old.cancel();
    }

    let (_, migrated) = {
        let _guard = LOG_CH_LOCK.lock();
        LOG_CH_BUFFERS.lock().remove(&targets[0].name()).unwrap()
    };
    assert_eq!(migrated.try_iter().collect::<Vec<_>>(), pending_entries[..capacity as usize]);
    assert!(targets.iter().all(|target| target.stats().queue_length == 0));
}
