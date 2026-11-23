use base64::Engine as _;
use anyhow::{Result, anyhow};
use async_trait::async_trait;
use parking_lot::Mutex;
use s3lite_etcd::{EtcdClient, KvBackend, RawEvent, RawWatch};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{Notify, broadcast};

pub(super) struct MemWatch {
    pub(super) prefix: Vec<u8>,
    pub(super) rx: broadcast::Receiver<RawEvent>,
}

#[async_trait]
impl RawWatch for MemWatch {
    async fn next(&mut self) -> Result<Option<Vec<RawEvent>>> {
        loop {
            match self.rx.recv().await {
                Ok(ev) => {
                    let key = match &ev {
                        RawEvent::Put(k) | RawEvent::Delete(k) => k,
                    };
                    if key.starts_with(&self.prefix) {
                        return Ok(Some(vec![ev]));
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return Ok(None),
            }
        }
    }
}
