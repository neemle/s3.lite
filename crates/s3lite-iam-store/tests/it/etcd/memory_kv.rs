//! The key-value client of etcd, kept in memory.
use async_trait::async_trait;
use s3lite_etcd::{KvBackend, RawEvent, RawWatch};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

pub(super) type KeyValues = BTreeMap<Vec<u8>, Vec<u8>>;

#[derive(Default)]
pub(super) struct MemoryKv {
    pub(super) records: Mutex<KeyValues>,
    pub(super) writes: AtomicUsize,
    pub(super) write_failure: Mutex<Option<(Vec<u8>, std::io::ErrorKind)>>,
    pub(super) read_failure: Mutex<Option<(Vec<u8>, std::io::ErrorKind)>>,
    pub(super) delete_failure: Mutex<Option<(Vec<u8>, std::io::ErrorKind)>>,
    pub(super) next_lease: AtomicI64,
    pub(super) leases: Mutex<HashSet<i64>>,
    pub(super) watches: Mutex<VecDeque<anyhow::Result<Box<dyn RawWatch>>>>,
    pub(super) watch_prefixes: Mutex<Vec<Vec<u8>>>,
    pub(super) range_pause: Mutex<Option<PausedRange>>,
    pub(super) lock_pause: Mutex<Option<Arc<RangePause>>>,
    pub(super) lock_failure: Mutex<Option<std::io::ErrorKind>>,
}

pub(super) struct PausedRange {
    pub(super) key: Vec<u8>,
    pub(super) prefix: bool,
    pub(super) pause: Arc<RangePause>,
}

#[derive(Default)]
pub(super) struct RangePause {
    pub(super) captured: tokio::sync::Notify,
    pub(super) resume: tokio::sync::Notify,
}

#[async_trait::async_trait]
impl KvBackend for MemoryKv {
    fn endpoints(&self) -> Vec<String> {
        Vec::new()
    }

    async fn range(
        &self, key: Vec<u8>, prefix: bool, keys_only: bool,
    ) -> anyhow::Result<Vec<(Vec<u8>, Vec<u8>)>> {
        {
            let mut failure = self.read_failure.lock().unwrap();
            if failure.as_ref().is_some_and(|(target, _)| *target == key) {
                return Err(std::io::Error::from(failure.take().unwrap().1).into());
            }
        }
        let entries = self.records.lock().unwrap().iter()
            .filter(|(stored, _)| if prefix { stored.starts_with(&key) } else { **stored == key })
            .map(|(stored, value)| (stored.clone(), if keys_only { Vec::new() } else { value.clone() }))
            .collect();
        let pause = {
            let mut pause = self.range_pause.lock().unwrap();
            if pause.as_ref().is_some_and(|target| prefix == target.prefix && key == target.key) {
                pause.take().map(|target| target.pause)
            } else {
                None
            }
        };
        if let Some(pause) = pause {
            pause.captured.notify_one();
            pause.resume.notified().await;
        }
        Ok(entries)
    }

    async fn put(&self, key: Vec<u8>, value: Vec<u8>, lease: i64) -> anyhow::Result<()> {
        assert!(lease == 0 || self.leases.lock().unwrap().contains(&lease));
        {
            let mut failure = self.write_failure.lock().unwrap();
            if failure.as_ref().is_some_and(|(target, _)| *target == key) {
                return Err(std::io::Error::from(failure.take().unwrap().1).into());
            }
        }
        self.records.lock().unwrap().insert(key, value);
        self.writes.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    async fn delete(&self, key: Vec<u8>, prefix: bool) -> anyhow::Result<()> {
        assert!(!prefix, "IAM deletes the indicated record");
        {
            let mut failure = self.delete_failure.lock().unwrap();
            if failure.as_ref().is_some_and(|(target, _)| *target == key) {
                return Err(std::io::Error::from(failure.take().unwrap().1).into());
            }
        }
        self.records.lock().unwrap().remove(&key);
        Ok(())
    }

    async fn grant(&self, ttl: i64) -> anyhow::Result<i64> {
        assert!(ttl > 0);
        let id = self.next_lease.fetch_add(1, Ordering::Relaxed) + 1;
        self.leases.lock().unwrap().insert(id);
        Ok(id)
    }

    async fn revoke(&self, lease: i64) -> anyhow::Result<()> {
        self.leases.lock().unwrap().remove(&lease);
        Ok(())
    }

    async fn keep_alive(&self, lease: i64) -> anyhow::Result<()> {
        anyhow::ensure!(self.leases.lock().unwrap().contains(&lease), "lease expired");
        Ok(())
    }

    async fn watch(&self, key_prefix: Vec<u8>) -> anyhow::Result<Box<dyn RawWatch>> {
        self.watch_prefixes.lock().unwrap().push(key_prefix);
        let next = self.watches.lock().unwrap().pop_front();
        match next {
            Some(script) => script,
            None => std::future::pending().await,
        }
    }

    async fn lock(&self, _: Vec<u8>, lease: i64) -> anyhow::Result<()> {
        anyhow::ensure!(self.leases.lock().unwrap().contains(&lease), "lock needs an active lease");
        if let Some(kind) = self.lock_failure.lock().unwrap().take() {
            return Err(std::io::Error::from(kind).into());
        }
        let pause = self.lock_pause.lock().unwrap().take();
        if let Some(pause) = pause {
            pause.captured.notify_one();
            pause.resume.notified().await;
        }
        Ok(())
    }
}

pub(super) struct ScriptedWatch(pub(super) VecDeque<anyhow::Result<Vec<RawEvent>>>);

#[async_trait::async_trait]
impl RawWatch for ScriptedWatch {
    async fn next(&mut self) -> anyhow::Result<Option<Vec<RawEvent>>> {
        self.0.pop_front().transpose()
    }
}
