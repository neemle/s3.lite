//! An in-memory etcd for the tests: an ordered key space with leases, ranges, prefix deletes, a log of every request in
//! the shape of the etcd v3 API paths, fault injection, and a watch and a lock for the clients that use them. It is a
//! `KvBackend`, so a test builds an `EtcdClient` over it and asserts what the client asks the cluster for.
#![allow(dead_code)]
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use base64::Engine as _;
use parking_lot::Mutex;
use s3lite_etcd::{EtcdClient, KvBackend, RawEvent, RawWatch};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{broadcast, Notify};

pub fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub value: Vec<u8>,
    pub lease: i64,
    pub mod_revision: i64,
}

#[derive(Clone, Debug)]
pub struct Logged {
    pub path: String,
    pub body: Value,
}

#[derive(Default)]
pub struct State {
    pub kv: BTreeMap<Vec<u8>, Entry>,
    pub leases: BTreeMap<i64, i64>,
    pub revision: i64,
    pub next_lease: i64,
    pub log: Vec<Logged>,
    /// every call fails with this message
    pub fail: Option<String>,
    /// calls to this path fail with this message
    pub fail_path: Option<(String, String)>,
    /// the n-th call (counted from 1, in the log) to this path fails with this message
    pub fail_call: Option<(String, usize, String)>,
    /// every put waits forever
    pub stall_puts: bool,
    /// lock name -> the lease holding it
    pub locks: BTreeMap<Vec<u8>, i64>,
}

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

#[derive(Clone)]
struct Mem {
    endpoint: String,
    state: Arc<Mutex<State>>,
    events: broadcast::Sender<RawEvent>,
    released: Arc<Notify>,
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

// the keys a range selects: the key itself, or every key below it
fn select(state: &State, key: &[u8], prefix: bool) -> Vec<Vec<u8>> {
    state.kv.keys().filter(|k| if prefix { k.starts_with(key) } else { k.as_slice() == key }).cloned().collect()
}

// the end of the range of every key below `key`
fn prefix_end(key: &[u8]) -> Vec<u8> {
    let mut end = key.to_vec();
    while let Some(last) = end.pop() {
        if last < 0xff {
            end.push(last + 1);
            return end;
        }
    }
    vec![0]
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

struct MemWatch {
    prefix: Vec<u8>,
    rx: broadcast::Receiver<RawEvent>,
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

/// One request seen by the operator webhook: method, request target, `Authorization` header.
pub type Seen = (String, String, Option<String>);

/// A bare HTTP/1.1 server for the operator webhook: answers every request with the configured status and body and
/// remembers the requests.
pub struct Webhook {
    pub endpoint: String,
    pub requests: Arc<Mutex<Vec<Seen>>>,
    pub reply: Arc<Mutex<(u16, String)>>,
    /// the next this many connections are closed without an answer
    pub drop_next: Arc<Mutex<usize>>,
}

impl Webhook {
    pub async fn start() -> Webhook {
        let tcp_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/webhook?x=1", tcp_listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let reply = Arc::new(Mutex::new((200u16, String::new())));
        let drop_next = Arc::new(Mutex::new(0usize));
        let (rq, rp, dropping) = (requests.clone(), reply.clone(), drop_next.clone());
        tokio::spawn(accept_webhook_connections(tcp_listener, rq, rp, dropping));
        Webhook {
            endpoint,
            requests,
            reply,
            drop_next,
        }
    }

    pub fn set_reply(&self, status: u16, body: &str) {
        *self.reply.lock() = (status, body.to_string());
    }
}

/// Whether the next connection is one of those the webhook has to close without an answer (and counts it).
fn drop_this_connection(dropping: &Mutex<usize>) -> bool {
    let mut remaining = dropping.lock();
    if *remaining == 0 {
        return false;
    }
    *remaining -= 1;
    true
}

async fn accept_webhook_connections(
    tcp_listener: tokio::net::TcpListener,
    rq: Arc<Mutex<Vec<Seen>>>,
    rp: Arc<Mutex<(u16, String)>>,
    dropping: Arc<Mutex<usize>>,
) {
    loop {
        let Ok((mut text, _)) = tcp_listener.accept().await else { return };
        if drop_this_connection(&dropping) {
            continue;
        }
        let (rq, rp) = (rq.clone(), rp.clone());
        tokio::spawn(async move { serve_webhook(&mut text, &rq, &rp).await });
    }
}

async fn serve_webhook(tcp_stream: &mut tokio::net::TcpStream, rq: &Mutex<Vec<Seen>>, rp: &Mutex<(u16, String)>) {
    let mut buffer = vec![0u8; 8192];
    let n = tcp_stream.read(&mut buffer).await.unwrap_or(0);
    let head = String::from_utf8_lossy(&buffer[..n]).to_string();
    let mut first = head.lines().next().unwrap_or("").split_whitespace();
    let (method, target) = (
        first.next().unwrap_or("").to_string(),
        first.next().unwrap_or("").to_string(),
    );
    let auth = head
        .lines()
        .find(|item| item.to_ascii_lowercase().starts_with("authorization:"))
        .map(|item| item[14..].trim().to_string());
    rq.lock().push((method, target, auth));
    let (status, body) = rp.lock().clone();
    let message = format!(
        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = tcp_stream.write_all(message.as_bytes()).await;
}
