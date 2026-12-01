use super::super::{Config, HTTP_LOGGER_EXTENSION, new};
use crate::domain::kernel::roundtrip::{ReqBody, RoundTripper, empty_body};
use crate::internal::store::{self, Key, Store};
use crate::pkg::net::parse_httpurl;
use ::http::{Request, Response};
use parking_lot::Mutex;
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;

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
        assert_eq!(key, &self.key);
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
        let count = request.headers()["x-minio-webhook-payload-count"].to_str()?;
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

    target.send_from_store(replay_key.clone()).unwrap();

    assert_eq!(*transport.0.lock(), ["2"]);
    assert_eq!(*backlog.deleted.lock(), [replay_key]);
}
