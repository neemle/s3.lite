//! The etcd client of the server: the operations the server needs on top of a [`KvBackend`] (the gRPC client of the
//! `etcd-client` crate, see `grpc`), with the `path_prefix` namespace of the etcd sub-system applied to every key: a key
//! the caller names is stored below the prefix and comes back without it (what clientv3's `namespace` wrappers did).
//!
//! * keys and values: [`EtcdClient::get`], [`EtcdClient::get_prefix`], [`EtcdClient::put`], [`EtcdClient::delete`],
//!   [`EtcdClient::delete_prefix`];
//! * leases: [`EtcdClient::grant`], [`EtcdClient::revoke`];
//! * [`EtcdClient::watch_prefix`]: the changes below a prefix;
//! * [`EtcdClient::lock`]: a distributed lock held by a lease that is kept alive until the lock is released.
use anyhow::Result;
use std::sync::Arc;
use std::time::Duration;

pub use crate::grpc::{EtcdConfig, EtcdTls};

/// How long a unary call may take before it fails like an unreachable cluster ("context deadline exceeded").
const DEFAULT_CALL_TIMEOUT: Duration = Duration::from_secs(30);

async fn bounded<T>(limit: Duration, fut: impl std::future::Future<Output = Result<T>>) -> Result<T> {
    match tokio::time::timeout(limit, fut).await {
        Ok(value) => value,
        Err(_) => Err(anyhow::Error::new(s3lite_ctx::CtxError::DeadlineExceeded)),
    }
}

/// One change below a watched prefix, as the backend reports it (keys are the full keys).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RawEvent {
    Put(Vec<u8>),
    Delete(Vec<u8>),
}

/// The stream of changes of one watch.
#[async_trait::async_trait]
pub trait RawWatch: Send {
    /// The next batch of changes; `None` when the watch ended.
    async fn next(&mut self) -> Result<Option<Vec<RawEvent>>>;
}

/// What the client needs from an etcd cluster; keys are full keys (the namespace is added above this trait).
#[async_trait::async_trait]
pub trait KvBackend: Send + Sync + 'static {
    fn endpoints(&self) -> Vec<String>;
    /// The pairs of one key, or of every key below it with `prefix`; the values are empty with `keys_only`.
    async fn range(&self, key: Vec<u8>, prefix: bool, keys_only: bool) -> Result<Vec<(Vec<u8>, Vec<u8>)>>;
    /// Writes a key; `lease` 0 attaches none.
    async fn put(&self, key: Vec<u8>, value: Vec<u8>, lease: i64) -> Result<()>;
    async fn delete(&self, key: Vec<u8>, prefix: bool) -> Result<()>;
    async fn grant(&self, ttl: i64) -> Result<i64>;
    async fn revoke(&self, lease: i64) -> Result<()>;
    async fn keep_alive(&self, lease: i64) -> Result<()>;
    async fn watch(&self, prefix: Vec<u8>) -> Result<Box<dyn RawWatch>>;
    /// Takes the lock `name` for the lease, waiting until it is free.
    async fn lock(&self, name: Vec<u8>, lease: i64) -> Result<()>;
}

/// One key of a listing, without the namespace prefix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyValue {
    pub key: String,
    pub value: Vec<u8>,
}

/// A change below a watched prefix: the key (without the namespace prefix) was written or deleted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WatchEvent {
    Put(String),
    Delete(String),
}

/// A connection to the cluster with a key namespace; cloning shares the connection.
#[derive(Clone)]
pub struct EtcdClient {
    backend: Arc<dyn KvBackend>,
    prefix: String,
    call_timeout: Duration,
}

impl EtcdClient {
    /// Connects to the cluster; every key the client touches lives below `path_prefix`.
    pub async fn connect(config: &EtcdConfig, path_prefix: &str) -> Result<EtcdClient> {
        Self::after_dial(config, path_prefix, crate::grpc::GrpcBackend::connect(config)).await
    }

    pub(super) async fn after_dial(
        config: &EtcdConfig,
        path_prefix: &str,
        dial: impl std::future::Future<Output = Result<crate::grpc::GrpcBackend>>,
    ) -> Result<Self> {
        let client = Self::with_backend(Arc::new(dial.await?), path_prefix);
        let call_timeout = if config.call_timeout.is_zero() { DEFAULT_CALL_TIMEOUT } else { config.call_timeout };
        Ok(Self { call_timeout, ..client })
    }

    /// A client over any backend (tests use an in-memory one).
    pub fn with_backend(backend: Arc<dyn KvBackend>, path_prefix: &str) -> EtcdClient {
        EtcdClient { backend, prefix: path_prefix.to_string(), call_timeout: DEFAULT_CALL_TIMEOUT }
    }

    pub fn endpoints(&self) -> Vec<String> {
        self.backend.endpoints()
    }

    fn full(&self, key: &str) -> Vec<u8> {
        format!("{}{}", self.prefix, key).into_bytes()
    }

    fn strip(&self, key: &[u8]) -> String {
        let k = String::from_utf8_lossy(key);
        k.strip_prefix(self.prefix.as_str()).unwrap_or(&k).to_string()
    }

    /// The value of one key, `None` when it does not exist.
    pub async fn get(&self, key: &str) -> Result<Option<Vec<u8>>> {
        let full = self.full(key);
        let kvs = bounded(self.call_timeout, self.backend.range(full.clone(), false, false)).await?;
        Ok(kvs.into_iter().find(|(k, _)| *k == full).map(|(_, value)| value))
    }

    /// The keys below `prefix` with their values (empty values with `keys_only`).
    pub async fn get_prefix(&self, prefix: &str, keys_only: bool) -> Result<Vec<KeyValue>> {
        let kvs = bounded(self.call_timeout, self.backend.range(self.full(prefix), true, keys_only)).await?;
        Ok(kvs.into_iter().map(|(k, value)| KeyValue { key: self.strip(&k), value }).collect())
    }

    /// Writes a key, attached to `lease` when given (the key goes away with the lease).
    pub async fn put(&self, key: &str, value: &[u8], lease: Option<i64>) -> Result<()> {
        bounded(self.call_timeout, self.backend.put(self.full(key), value.to_vec(), lease.unwrap_or(0))).await
    }

    pub async fn delete(&self, key: &str) -> Result<()> {
        bounded(self.call_timeout, self.backend.delete(self.full(key), false)).await
    }

    /// Deletes every key below `prefix`.
    pub async fn delete_prefix(&self, prefix: &str) -> Result<()> {
        bounded(self.call_timeout, self.backend.delete(self.full(prefix), true)).await
    }

    /// A lease of `ttl` seconds; its id.
    pub async fn grant(&self, ttl: i64) -> Result<i64> {
        bounded(self.call_timeout, self.backend.grant(ttl)).await
    }

    pub async fn revoke(&self, lease: i64) -> Result<()> {
        bounded(self.call_timeout, self.backend.revoke(lease)).await
    }

    /// Starts watching the keys below `prefix`.
    pub async fn watch_prefix(&self, prefix: &str) -> Result<EtcdWatch> {
        Ok(EtcdWatch { raw: self.backend.watch(self.full(prefix)).await?, prefix: self.prefix.clone() })
    }

    /// Takes the lock `name` (below the namespace), waiting until it is free. The lock is held by a lease of `ttl` seconds
    /// that is kept alive until [`EtcdLock::release`]; dropping the lock revokes the lease too, which releases it.
    pub async fn lock(&self, name: &str, ttl: i64) -> Result<EtcdLock> {
        let lease = self.grant(ttl).await?;
        let keepalive = tokio::spawn(keep_alive(self.backend.clone(), lease, ttl));
        let lock = EtcdLock { client: self.clone(), lease, keepalive };
        // an error (or the caller dropping this future while waiting) drops `lock`, which revokes the lease
        self.backend.lock(self.full(name), lease).await?;
        Ok(lock)
    }
}

// renews the lease every third of its TTL until the task is aborted or the lease is gone
async fn keep_alive(backend: Arc<dyn KvBackend>, lease: i64, ttl: i64) {
    let every = Duration::from_secs((ttl.max(3) / 3) as u64);
    loop {
        tokio::time::sleep(every).await;
        if backend.keep_alive(lease).await.is_err() {
            return;
        }
    }
}

/// A held lock; releasing it (or dropping it) revokes the lease behind it.
pub struct EtcdLock {
    client: EtcdClient,
    lease: i64,
    keepalive: tokio::task::JoinHandle<()>,
}

impl EtcdLock {
    /// Revokes the lease, which releases the lock.
    pub async fn release(mut self) -> Result<()> {
        self.keepalive.abort();
        let lease = std::mem::take(&mut self.lease);
        self.client.revoke(lease).await
    }
}

impl Drop for EtcdLock {
    fn drop(&mut self) {
        self.keepalive.abort();
        if self.lease == 0 {
            return;
        }
        let (client, lease) = (self.client.clone(), self.lease);
        let revoke = async move {
            let _ = tokio::time::timeout(Duration::from_secs(5), client.revoke(lease)).await;
        };
        if let Ok(runtime_handle) = tokio::runtime::Handle::try_current() {
            runtime_handle.spawn(revoke);
        }
    }
}

/// The changes below a watched prefix.
pub struct EtcdWatch {
    raw: Box<dyn RawWatch>,
    prefix: String,
}

impl EtcdWatch {
    /// The next batch of changes; `None` when the watch ended. An error ends the watch too (start a new one).
    pub async fn next(&mut self) -> Result<Option<Vec<WatchEvent>>> {
        let Some(events) = self.raw.next().await? else {
            return Ok(None);
        };
        let strip = |key: &[u8]| {
            let k = String::from_utf8_lossy(key);
            k.strip_prefix(self.prefix.as_str()).unwrap_or(&k).to_string()
        };
        Ok(Some(
            events
                .into_iter()
                .map(|ev| match ev {
                    RawEvent::Put(k) => WatchEvent::Put(strip(&k)),
                    RawEvent::Delete(k) => WatchEvent::Delete(strip(&k)),
                })
                .collect(),
        ))
    }
}

// the legacy config files `pkg::quick` loads can live in etcd
#[async_trait::async_trait]
impl s3lite_config::pkg::quick::ConfigStore for EtcdClient {
    async fn get(&self, key: &str) -> Result<Option<Vec<u8>>> {
        EtcdClient::get(self, key).await
    }

    fn endpoints(&self) -> Vec<String> {
        EtcdClient::endpoints(self)
    }
}
