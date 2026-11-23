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
use crate::gateway::entry::Entry;
use crate::gateway::logged::Logged;
use crate::gateway::state::State;
use crate::gateway::mem::Mem;

pub struct Gateway {
    pub endpoint: String,
    pub state: Arc<Mutex<State>>,
    events: broadcast::Sender<RawEvent>,
    released: Arc<Notify>,
}

impl Gateway {
pub async fn start() -> Gateway {
        let (events, _) = broadcast::channel(64);
        Gateway {
            endpoint: "http://127.0.0.1:2379".to_string(),
            state: Arc::new(Mutex::new(State { next_lease: 100, ..Default::default() })),
            events,
            released: Arc::new(Notify::new()),
        }
    }

/// A client over this in-memory etcd, with the namespace `prefix`.
    pub fn client(&self, prefix: &str) -> EtcdClient {
        EtcdClient::with_backend(Arc::new(self.backend()), prefix)
    }

fn backend(&self) -> Mem {
        Mem { endpoint: self.endpoint.clone(), state: self.state.clone(), events: self.events.clone(), released: self.released.clone() }
    }

pub fn put(&self, key: &str, value: &str) {
        let mut st = self.state.lock();
        st.revision += 1;
        let rev = st.revision;
        st.kv.insert(key.as_bytes().to_vec(), Entry { value: value.as_bytes().to_vec(), lease: 0, mod_revision: rev });
    }

pub fn get(&self, key: &str) -> Option<String> {
        self.state.lock().kv.get(key.as_bytes()).map(|entry| String::from_utf8_lossy(&entry.value).to_string())
    }

pub fn lease_of(&self, key: &str) -> Option<i64> {
        self.state.lock().kv.get(key.as_bytes()).map(|entry| entry.lease)
    }

pub fn keys(&self) -> Vec<String> {
        self.state.lock().kv.keys().map(|k| String::from_utf8_lossy(k).to_string()).collect()
    }

pub fn paths(&self) -> Vec<String> {
        self.state.lock().log.iter().map(|item| item.path.clone()).collect()
    }

pub fn calls(&self, path: &str) -> Vec<Logged> {
        self.state.lock().log.iter().filter(|item| item.path == path).cloned().collect()
    }
}
