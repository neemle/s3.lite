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
use crate::gateway::b64_webhook::{b64, prefix_end, select};
use crate::gateway::entry::Entry;
use crate::gateway::logged::Logged;
use crate::gateway::state::State;
use crate::gateway::mem_watch::MemWatch;

#[derive(Clone)]
pub(super) struct Mem {
    pub(super) endpoint: String,
    pub(super) state: Arc<Mutex<State>>,
    pub(super) events: broadcast::Sender<RawEvent>,
    pub(super) released: Arc<Notify>,
}

impl Mem {
// logs the call and applies the fault injection
    fn enter(&self, path: &str, body: Value) -> Result<()> {
        let mut st = self.state.lock();
        st.log.push(Logged { path: path.to_string(), body });
        if let Some(message) = &st.fail {
            return Err(anyhow!("{message}"));
        }
        if let Some((part, message)) = &st.fail_path
            && part == path
        {
            return Err(anyhow!("{message}"));
        }
        match &st.fail_call {
            Some((part, nth, message)) if part == path && st.log.iter().filter(|item| item.path == path).count() == *nth => Err(anyhow!("{message}")),
            _ => Ok(()),
        }
    }
}

#[async_trait]
impl KvBackend for Mem {
    fn endpoints(&self) -> Vec<String> {
        vec![self.endpoint.clone()]
    }

    async fn range(&self, key: Vec<u8>, prefix: bool, keys_only: bool) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
        let range_end = if prefix { b64(&prefix_end(&key)) } else { String::new() };
        self.enter("/v3/kv/range", json!({"key": b64(&key), "range_end": range_end, "keys_only": keys_only}))?;
        let st = self.state.lock();
        let value = |k: &Vec<u8>| if keys_only { Vec::new() } else { st.kv[k].value.clone() };
        Ok(select(&st, &key, prefix).iter().map(|k| (k.clone(), value(k))).collect())
    }

    async fn put(&self, key: Vec<u8>, value: Vec<u8>, lease: i64) -> Result<()> {
        if self.state.lock().stall_puts {
            std::future::pending::<()>().await;
        }
        self.enter("/v3/kv/put", json!({"key": b64(&key), "value": b64(&value), "lease": lease.to_string()}))?;
        let mut st = self.state.lock();
        st.revision += 1;
        let rev = st.revision;
        st.kv.insert(key.clone(), Entry { value, lease, mod_revision: rev });
        let _ = self.events.send(RawEvent::Put(key));
        Ok(())
    }

    async fn delete(&self, key: Vec<u8>, prefix: bool) -> Result<()> {
        let range_end = if prefix { b64(&prefix_end(&key)) } else { String::new() };
        self.enter("/v3/kv/deleterange", json!({"key": b64(&key), "range_end": range_end}))?;
        let mut st = self.state.lock();
        for k in select(&st, &key, prefix) {
            st.kv.remove(&k);
            let _ = self.events.send(RawEvent::Delete(k));
        }
        st.revision += 1;
        Ok(())
    }

    async fn grant(&self, ttl: i64) -> Result<i64> {
        self.enter("/v3/lease/grant", json!({"TTL": ttl.to_string()}))?;
        let mut st = self.state.lock();
        st.next_lease += 1;
        let id = st.next_lease;
        st.leases.insert(id, ttl);
        Ok(id)
    }

    async fn revoke(&self, lease: i64) -> Result<()> {
        self.enter("/v3/lease/revoke", json!({"ID": lease.to_string()}))?;
        let mut st = self.state.lock();
        st.leases.remove(&lease);
        st.kv.retain(|_, entry| entry.lease != lease);
        st.locks.retain(|_, lock| *lock != lease);
        self.released.notify_waiters();
        Ok(())
    }

    async fn keep_alive(&self, lease: i64) -> Result<()> {
        self.enter("/v3/lease/keepalive", json!({"ID": lease.to_string()}))?;
        if self.state.lock().leases.contains_key(&lease) {
            return Ok(());
        }
        Err(anyhow!("lease {lease} is gone"))
    }

    async fn watch(&self, prefix: Vec<u8>) -> Result<Box<dyn RawWatch>> {
        self.enter("/v3/watch", json!({"key": b64(&prefix)}))?;
        Ok(Box::new(MemWatch { prefix, rx: self.events.subscribe() }))
    }

    async fn lock(&self, name: Vec<u8>, lease: i64) -> Result<()> {
        self.enter("/v3/lock/lock", json!({"name": b64(&name), "lease": lease.to_string()}))?;
        loop {
            let freed = self.released.notified();
            tokio::pin!(freed);
            freed.as_mut().enable();
            {
                let mut st = self.state.lock();
                if !st.locks.contains_key(&name) {
                    st.locks.insert(name.clone(), lease);
                    return Ok(());
                }
            }
            freed.await;
        }
    }
}
