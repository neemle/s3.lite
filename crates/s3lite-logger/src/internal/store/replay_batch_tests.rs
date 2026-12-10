use crate::internal::store::{self, BatchConfig, Store, StoreTarget, new_batch};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

mod memory_batches_and_streams;
mod replay_scans_and_batch_writes;

type Item = String;

struct TestTarget {
    fail_first: usize,
    calls: AtomicUsize,
    sent: parking_lot::Mutex<Vec<String>>,
}

impl StoreTarget for TestTarget {
    fn name(&self) -> String {
        "test target".to_owned()
    }

    fn send_from_store(&self, key: store::Key) -> anyhow::Result<()> {
        let attempt = self.calls.fetch_add(1, Ordering::SeqCst);
        anyhow::ensure!(attempt >= self.fail_first, "target offline");
        self.sent.lock().push(key.string());
        Ok(())
    }
}

#[derive(Default)]
struct MemoryStore {
    entries: parking_lot::Mutex<BTreeMap<String, (store::Key, Vec<Item>)>>,
    next: AtomicUsize,
    refuse_next_put: AtomicBool,
    refuse_next_put_multiple: AtomicBool,
}

impl MemoryStore {
    fn key(&self, item_count: i32, compress: bool) -> store::Key {
        store::Key {
            name: format!("memory-{}", self.next.fetch_add(1, Ordering::SeqCst)),
            compress,
            extension: ".test".to_string(),
            item_count,
        }
    }
}

impl Store<Item> for MemoryStore {
    fn put(&self, item: Item) -> anyhow::Result<store::Key> {
        if self.refuse_next_put.swap(false, Ordering::SeqCst) {
            return Err(store::StoreError::NotConnected.into());
        }
        let key = self.key(1, false);
        self.entries.lock().insert(key.string(), (key.clone(), vec![item]));
        Ok(key)
    }

    fn put_multiple(&self, items: Vec<Item>) -> anyhow::Result<store::Key> {
        if self.refuse_next_put_multiple.swap(false, Ordering::SeqCst) {
            return Err(store::StoreError::NotConnected.into());
        }
        let key = self.key(items.len() as i32, true);
        self.entries.lock().insert(key.string(), (key.clone(), items));
        Ok(key)
    }

    fn get_value(&self, key: &store::Key) -> anyhow::Result<Item> {
        self.get_multiple(key)?.into_iter().next().ok_or_else(|| anyhow::anyhow!("no item in store entry {}", key.string()))
    }

    fn get_multiple(&self, key: &store::Key) -> anyhow::Result<Vec<Item>> {
        self.entries
            .lock()
            .get(&key.string())
            .map(|(_, items)| items.clone())
            .ok_or_else(|| anyhow::anyhow!("no item in store entry {}", key.string()))
    }

    fn get_raw(&self, key: &store::Key) -> anyhow::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        for item in self.get_multiple(key)? {
            serde_json::to_writer(&mut bytes, &item)?;
            bytes.push(b'\n');
        }
        Ok(bytes)
    }

    fn length(&self) -> i32 {
        self.entries.lock().len() as i32
    }

    fn list_all(&self) -> Vec<store::Key> {
        self.entries.lock().values().map(|(key, _)| key.clone()).collect()
    }

    fn delete_key(&self, key: &store::Key) -> anyhow::Result<()> {
        self.entries.lock().remove(&key.string());
        Ok(())
    }

    fn open(&self) -> anyhow::Result<()> {
        Ok(())
    }
}
