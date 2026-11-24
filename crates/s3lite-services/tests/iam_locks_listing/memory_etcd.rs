//! An etcd in the test process: an ordered key space behind the `KvBackend` of the client, with watches over a broadcast
//! channel and switches that make the cluster fail, so the IAM store sees the answers of a real cluster without a network.
use anyhow::{Result, anyhow};
use async_trait::async_trait;
use parking_lot::Mutex;
use s3lite_etcd::{EtcdClient, KvBackend, RawEvent, RawWatch};
use std::collections::BTreeMap;
use std::sync::Arc;
use tokio::sync::broadcast;

#[derive(Default)]
struct Cluster {
    keys: BTreeMap<Vec<u8>, Vec<u8>>,
    /// every call fails with this text
    failure: Option<String>,
    /// the reads below this key prefix fail with this text
    range_failure: Option<(Vec<u8>, String)>,
    /// the writes and deletes below this key prefix fail with this text
    write_failure: Option<(Vec<u8>, String)>,
    /// the next watch ends at once
    end_watches: bool,
    /// the next watch fails to start
    refuse_watches: bool,
    /// the stream of the next watch answers its first read with an error
    fail_streams: bool,
    /// a lock is never given
    hold_locks: bool,
    /// the number of watches started
    watches_started: usize,
    /// the number of calls made, and the number of the one call that fails once
    calls: usize,
    fail_at: Option<usize>,
}

/// The cluster; clones share it.
#[derive(Clone)]
pub struct MemoryEtcd {
    cluster: Arc<Mutex<Cluster>>,
    changes: broadcast::Sender<RawEvent>,
}

impl Default for MemoryEtcd {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryEtcd {
    pub fn new() -> Self {
        let (changes, _) = broadcast::channel(256);
        Self { cluster: Arc::new(Mutex::new(Cluster::default())), changes }
    }

    /// A client below the namespace `prefix`.
    pub fn client(&self, prefix: &str) -> Arc<EtcdClient> {
        Arc::new(EtcdClient::with_backend(Arc::new(self.clone()), prefix))
    }

    /// The value of a full key.
    pub fn value(&self, key: &str) -> Option<Vec<u8>> {
        self.cluster.lock().keys.get(key.as_bytes()).cloned()
    }

    /// The full keys below a prefix.
    pub fn keys(&self, prefix: &str) -> Vec<String> {
        self.cluster.lock().keys.keys().filter(|key| key.starts_with(prefix.as_bytes())).map(|key| String::from_utf8_lossy(key).into_owned()).collect()
    }

    /// Writes a full key as another member of the cluster would (watchers are told).
    pub fn write(&self, key: &str, value: &[u8]) {
        self.cluster.lock().keys.insert(key.as_bytes().to_vec(), value.to_vec());
        let _ = self.changes.send(RawEvent::Put(key.as_bytes().to_vec()));
    }

    /// Every call fails with this text until [`MemoryEtcd::recover`].
    pub fn fail_with(&self, text: &str) {
        self.cluster.lock().failure = Some(text.to_string());
    }

    /// The reads of the keys below `prefix` (a full key prefix) fail with this text until [`MemoryEtcd::recover`].
    pub fn fail_reads_below(&self, prefix: &str, text: &str) {
        self.cluster.lock().range_failure = Some((prefix.as_bytes().to_vec(), text.to_string()));
    }

    /// The writes and the deletes of the keys below `prefix` fail with this text until [`MemoryEtcd::recover`].
    pub fn fail_writes_below(&self, prefix: &str, text: &str) {
        self.cluster.lock().write_failure = Some((prefix.as_bytes().to_vec(), text.to_string()));
    }

    /// The call made `offset` calls from now fails once (0: the next one).
    pub fn fail_call_in(&self, offset: usize) {
        let mut cluster = self.cluster.lock();
        cluster.fail_at = Some(cluster.calls + offset);
    }

    /// The number of calls made so far.
    pub fn calls(&self) -> usize {
        self.cluster.lock().calls
    }

    pub fn recover(&self) {
        let mut cluster = self.cluster.lock();
        cluster.failure = None;
        cluster.range_failure = None;
        cluster.write_failure = None;
    }

    /// The next watch is confirmed and ends at once.
    pub fn end_next_watch(&self) {
        self.cluster.lock().end_watches = true;
    }

    /// The next watch cannot be started.
    pub fn refuse_next_watch(&self) {
        self.cluster.lock().refuse_watches = true;
    }

    /// The next watch starts and its stream fails at the first read.
    pub fn fail_next_watch_stream(&self) {
        self.cluster.lock().fail_streams = true;
    }

    /// Every lock that is asked for is awaited for good (until the caller gives up).
    pub fn hold_locks(&self) {
        self.cluster.lock().hold_locks = true;
    }

    pub fn watches_started(&self) -> usize {
        self.cluster.lock().watches_started
    }

    fn check_write(&self, key: &[u8]) -> Result<()> {
        match &self.cluster.lock().write_failure {
            Some((prefix, text)) if key.starts_with(prefix) => Err(anyhow!("{text}")),
            _ => Ok(()),
        }
    }

    fn check(&self) -> Result<()> {
        let mut cluster = self.cluster.lock();
        let call = cluster.calls;
        cluster.calls += 1;
        if cluster.fail_at == Some(call) {
            cluster.fail_at = None;
            return Err(anyhow!("etcd call {call} failed"));
        }
        match &cluster.failure {
            Some(text) => Err(anyhow!("{text}")),
            None => Ok(()),
        }
    }
}

struct Changes {
    prefix: Vec<u8>,
    receiver: broadcast::Receiver<RawEvent>,
    ends_now: bool,
    fails_now: bool,
}

#[async_trait]
impl RawWatch for Changes {
    async fn next(&mut self) -> Result<Option<Vec<RawEvent>>> {
        if std::mem::take(&mut self.fails_now) {
            return Err(anyhow!("the watch stream failed"));
        }
        if self.ends_now {
            return Ok(None);
        }
        loop {
            match self.receiver.recv().await {
                Ok(event) => {
                    let key = match &event {
                        RawEvent::Put(key) | RawEvent::Delete(key) => key,
                    };
                    if key.starts_with(&self.prefix) {
                        return Ok(Some(vec![event]));
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return Ok(None),
            }
        }
    }
}

#[async_trait]
impl KvBackend for MemoryEtcd {
    fn endpoints(&self) -> Vec<String> {
        vec!["http://127.0.0.1:2379".to_string()]
    }

    async fn range(&self, key: Vec<u8>, prefix: bool, keys_only: bool) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
        self.check()?;
        let cluster = self.cluster.lock();
        if let Some((prefix, text)) = &cluster.range_failure
            && key.starts_with(prefix) {
                return Err(anyhow!("{text}"));
            }
        Ok(cluster
            .keys
            .iter()
            .filter(|(candidate, _)| if prefix { candidate.starts_with(&key) } else { **candidate == key })
            .map(|(candidate, value)| (candidate.clone(), if keys_only { Vec::new() } else { value.clone() }))
            .collect())
    }

    async fn put(&self, key: Vec<u8>, value: Vec<u8>, _lease: i64) -> Result<()> {
        self.check()?;
        self.check_write(&key)?;
        self.cluster.lock().keys.insert(key.clone(), value);
        let _ = self.changes.send(RawEvent::Put(key));
        Ok(())
    }

    async fn delete(&self, key: Vec<u8>, prefix: bool) -> Result<()> {
        self.check()?;
        self.check_write(&key)?;
        let removed: Vec<Vec<u8>> = {
            let mut cluster = self.cluster.lock();
            let doomed: Vec<Vec<u8>> = cluster.keys.keys().filter(|candidate| if prefix { candidate.starts_with(&key) } else { **candidate == key }).cloned().collect();
            for candidate in &doomed {
                cluster.keys.remove(candidate);
            }
            doomed
        };
        for candidate in removed {
            let _ = self.changes.send(RawEvent::Delete(candidate));
        }
        Ok(())
    }

    async fn grant(&self, _ttl: i64) -> Result<i64> {
        self.check()?;
        Ok(1)
    }

    async fn revoke(&self, _lease: i64) -> Result<()> {
        self.check()
    }

    async fn keep_alive(&self, _lease: i64) -> Result<()> {
        self.check()
    }

    async fn watch(&self, prefix: Vec<u8>) -> Result<Box<dyn RawWatch>> {
        self.check()?;
        let mut cluster = self.cluster.lock();
        if std::mem::take(&mut cluster.refuse_watches) {
            return Err(anyhow!("watch refused"));
        }
        cluster.watches_started += 1;
        let ends_now = std::mem::take(&mut cluster.end_watches);
        let fails_now = std::mem::take(&mut cluster.fail_streams);
        Ok(Box::new(Changes { prefix, receiver: self.changes.subscribe(), ends_now, fails_now }))
    }

    async fn lock(&self, _name: Vec<u8>, _lease: i64) -> Result<()> {
        self.check()?;
        if self.cluster.lock().hold_locks {
            std::future::pending::<()>().await;
        }
        Ok(())
    }
}
