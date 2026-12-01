use crate::internal::store::{self, BatchConfig, Store, StoreTarget, new_batch};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

#[test]
fn memory_only_batch_keeps_accepted_items_when_it_reaches_the_limit() {
    let batch = new_batch(BatchConfig::<Item> {
        limit: 1,
        store: None,
        commit_timeout: Duration::ZERO,
        log: None,
    });
    batch.add_entry("accepted".into()).unwrap();

    let error = batch.add_entry("overflow".into()).unwrap_err();
    batch.close().unwrap();

    assert_eq!(error.to_string(), store::ERR_BATCH_FULL);
    assert_eq!(batch.length(), 1);
}

#[test]
fn periodic_commits_retry_transient_write_failures_with_or_without_a_logger() {
    for report_error in [true, false] {
        let memory = Arc::new(MemoryStore {
            refuse_next_put: AtomicBool::new(true),
            ..Default::default()
        });
        let (logged, errors) = std::sync::mpsc::channel();
        let logger: store::Logger = Arc::new(move |_, error, _, _| {
            logged.send(error.unwrap().to_string()).unwrap();
        });
        let batch = new_batch(BatchConfig::<Item> {
            limit: 1,
            store: Some(memory.clone()),
            commit_timeout: Duration::from_millis(10),
            log: report_error.then_some(logger),
        });
        batch.add_entry("accepted".into()).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while memory.length() == 0 && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        let keys = memory.list_all();
        batch.close().unwrap();

        assert!(!memory.refuse_next_put.load(Ordering::SeqCst));
        assert_eq!(keys.len(), 1);
        assert_eq!(memory.get_value(&keys[0]).unwrap(), "accepted");
        if report_error {
            assert_eq!(errors.try_recv().unwrap(), "not connected to target server/service");
        }
    }
}

#[tokio::test]
async fn an_idle_replayer_returns_when_cancelled_or_when_its_offers_end() {
    for close_channel in [true, false] {
        let (sender, receiver) = tokio::sync::mpsc::channel(1);
        let _sender = (!close_channel).then_some(sender);
        let cancel = tokio_util::sync::CancellationToken::new();
        if !close_channel {
            cancel.cancel();
        }
        let target = Arc::new(TestTarget {
            fail_first: 0,
            calls: AtomicUsize::new(0),
            sent: Default::default(),
        });
        let log: store::Logger = Arc::new(|_, error, _, _| panic!("unexpected replay error: {error:?}"));

        tokio::time::timeout(
            Duration::from_secs(5),
            store::send_items(target.clone(), receiver, cancel, log),
        ).await.unwrap();

        assert_eq!(target.calls.load(Ordering::SeqCst), 0);
        assert!(target.sent.lock().is_empty());
    }
}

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

#[tokio::test(start_paused = true)]
async fn strict_unit_stream_items_sends_memory_keys_once_and_stops_after_cancel() {
    let memory = Arc::new(MemoryStore::default());
    memory.put("first".into()).unwrap();
    memory.put("second".into()).unwrap();
    let store: Arc<dyn Store<Item>> = memory;
    let target = Arc::new(TestTarget { fail_first: 0, calls: AtomicUsize::new(0), sent: Default::default() });
    let target_port: Arc<dyn StoreTarget> = target.clone();
    let done = tokio_util::sync::CancellationToken::new();
    let log: store::Logger = Arc::new(|_c, _e, _id, _| {});

    store::stream_items(store, target_port, done.clone(), log);
    for _ in 0..8 {
        if target.sent.lock().len() == 2 {
            break;
        }
        tokio::task::yield_now().await;
    }
    let mut sent = target.sent.lock().clone();
    sent.sort();
    assert_eq!(sent, ["memory-0.test", "memory-1.test"]);
    assert_eq!(target.calls.load(Ordering::SeqCst), 2);

    done.cancel();
    tokio::task::yield_now().await;
    assert_eq!(target.calls.load(Ordering::SeqCst), 2);
}

#[tokio::test(start_paused = true)]
async fn strict_unit_stream_items_cancellation_stops_a_failed_key_before_the_next() {
    let memory = Arc::new(MemoryStore::default());
    memory.put("first".into()).unwrap();
    memory.put("second".into()).unwrap();
    let store: Arc<dyn Store<Item>> = memory;
    let target = Arc::new(TestTarget { fail_first: 10, calls: AtomicUsize::new(0), sent: Default::default() });
    let target_port: Arc<dyn StoreTarget> = target.clone();
    let done = tokio_util::sync::CancellationToken::new();
    let log: store::Logger = Arc::new(|_c, _e, _id, _| {});

    store::stream_items(store, target_port, done.clone(), log);
    for _ in 0..8 {
        if target.calls.load(Ordering::SeqCst) > 0 {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert_eq!(target.calls.load(Ordering::SeqCst), 1);
    done.cancel();
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
    assert_eq!(target.calls.load(Ordering::SeqCst), 1);
    assert!(target.sent.lock().is_empty());
}

#[tokio::test(start_paused = true)]
async fn strict_unit_replay_items_cancels_while_memory_output_is_full() {
    let memory = Arc::new(MemoryStore::default());
    let first = memory.put("first".into()).unwrap();
    memory.put("second".into()).unwrap();
    let done = tokio_util::sync::CancellationToken::new();
    let mut receiver = store::replay_items(memory, done.clone());
    for _ in 0..8 {
        if !receiver.is_empty() {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert_eq!(receiver.len(), 1);

    done.cancel();
    for _ in 0..8 {
        if receiver.is_closed() {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert!(receiver.is_closed(), "the replay exits with the first key still buffered");
    assert_eq!(receiver.recv().await, Some(first));
    assert_eq!(receiver.recv().await, None);
}

#[tokio::test(start_paused = true)]
async fn replay_offers_only_the_unacknowledged_key_on_the_next_scan() {
    let memory = Arc::new(MemoryStore::default());
    let acknowledged = memory.put("delivered".into()).unwrap();
    let pending = memory.put("retry".into()).unwrap();
    let done = tokio_util::sync::CancellationToken::new();
    let mut receiver = store::replay_items(memory.clone(), done.clone());

    tokio::time::timeout(Duration::from_secs(4), async {
        assert_eq!(receiver.recv().await, Some(acknowledged.clone()));
        memory.delete_key(&acknowledged).unwrap();
        assert_eq!(receiver.recv().await, Some(pending.clone()));
        assert_eq!(receiver.recv().await, Some(pending.clone()));
    }).await.unwrap();

    memory.delete_key(&pending).unwrap();
    done.cancel();
    assert_eq!(receiver.recv().await, None);
}

#[test]
fn an_in_memory_store_observes_batch_flushes_and_replay() {
    let memory = Arc::new(MemoryStore::default());
    let memory_store: Arc<dyn Store<Item>> = memory.clone();
    let batch = new_batch::<Item>(BatchConfig {
        limit: 2,
        store: Some(memory_store.clone()),
        commit_timeout: Duration::from_hours(1),
        log: None,
    });
    batch.add_entry("item0".into()).unwrap();
    batch.add_entry("item1".into()).unwrap();
    batch.add_entry("item2".into()).unwrap();
    assert_eq!((batch.length(), memory_store.length()), (1, 1));
    batch.close().unwrap();

    let mut keys = memory_store.list_all();
    keys.sort_by_key(|key| key.item_count);
    assert_eq!(keys.iter().map(|key| key.item_count).collect::<Vec<_>>(), [1, 2]);
    let stored: Vec<Item> = keys.iter().flat_map(|key| memory_store.get_multiple(key).unwrap()).collect();
    assert_eq!(stored, vec!["item2", "item0", "item1"]);

    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    runtime.block_on(async move {
        let done = tokio_util::sync::CancellationToken::new();
        let mut replay = store::replay_items(memory_store, done.clone());
        let first = replay.recv().await.unwrap();
        assert!(replay.recv().await.is_some(), "unacknowledged keys are offered again");
        done.cancel();
        while replay.recv().await.is_some() {}
        assert!(first.item_count > 0);
    });
}

#[test]
fn strict_unit_batch_close_with_an_empty_store_makes_no_write() {
    let memory = Arc::new(MemoryStore {
        refuse_next_put: AtomicBool::new(true),
        refuse_next_put_multiple: AtomicBool::new(true),
        ..Default::default()
    });
    let batch = new_batch::<Item>(BatchConfig {
        limit: 2,
        store: Some(memory.clone()),
        commit_timeout: Duration::from_hours(1),
        log: None,
    });

    batch.close().unwrap();
    assert_eq!(batch.length(), 0);
    assert!(memory.list_all().is_empty());
    assert!(memory.refuse_next_put.load(Ordering::SeqCst));
    assert!(memory.refuse_next_put_multiple.load(Ordering::SeqCst));
}

#[test]
fn strict_unit_batch_retries_the_pending_item_after_a_single_write_failure() {
    let memory = Arc::new(MemoryStore {
        refuse_next_put: AtomicBool::new(true),
        ..Default::default()
    });
    let batch = new_batch::<Item>(BatchConfig {
        limit: 1,
        store: Some(memory.clone()),
        commit_timeout: Duration::from_hours(1),
        log: None,
    });
    batch.add_entry("pending".into()).unwrap();

    let failure = batch.add_entry("refused".into()).unwrap_err();
    assert_eq!(failure.downcast_ref::<store::StoreError>(), Some(&store::StoreError::NotConnected));
    assert_eq!(batch.length(), 1);
    assert!(memory.list_all().is_empty());

    batch.close().unwrap();
    let keys = memory.list_all();
    assert_eq!(keys.len(), 1);
    assert_eq!((keys[0].item_count, keys[0].compress), (1, false));
    assert_eq!(memory.get_multiple(&keys[0]).unwrap(), vec!["pending"]);
}

#[test]
fn a_successfully_persisted_single_entry_is_removed_from_the_batch() {
    let memory = Arc::new(MemoryStore::default());
    let batch = new_batch::<Item>(BatchConfig {
        limit: 1,
        store: Some(memory.clone()),
        commit_timeout: Duration::from_hours(1),
        log: None,
    });
    batch.add_entry("first notification".into()).unwrap();
    batch.add_entry("second notification".into()).unwrap();
    batch.close().unwrap();
    batch.close().unwrap();

    let keys = memory.list_all();
    assert_eq!(keys.iter().map(|key| key.item_count).collect::<Vec<_>>(), [1, 1]);
    assert_eq!(memory.get_value(&keys[0]).unwrap(), "first notification");
    assert_eq!(memory.get_value(&keys[1]).unwrap(), "second notification");
    assert_eq!(batch.length(), 0);
}

#[test]
fn a_failed_multi_item_write_retains_previously_accepted_entries_for_retry() {
    let memory = Arc::new(MemoryStore {
        refuse_next_put_multiple: AtomicBool::new(true),
        ..Default::default()
    });
    let batch = new_batch::<Item>(BatchConfig {
        limit: 2,
        store: Some(memory.clone()),
        commit_timeout: Duration::from_hours(1),
        log: None,
    });
    batch.add_entry("first".into()).unwrap();
    batch.add_entry("second".into()).unwrap();

    let failure = batch.add_entry("refused".into()).unwrap_err();
    assert_eq!(failure.downcast_ref::<store::StoreError>(), Some(&store::StoreError::NotConnected));
    assert_eq!(batch.length(), 2);
    assert!(memory.list_all().is_empty());

    batch.add_entry("after retry".into()).unwrap();
    assert_eq!(batch.length(), 1);
    assert_eq!(memory.length(), 1);
    batch.close().unwrap();

    let mut keys = memory.list_all();
    keys.sort_by_key(|key| key.item_count);
    assert_eq!(keys.iter().map(|key| (key.item_count, key.compress)).collect::<Vec<_>>(), [(1, false), (2, true)]);
    assert_eq!(memory.get_multiple(&keys[0]).unwrap(), vec!["after retry"]);
    assert_eq!(memory.get_multiple(&keys[1]).unwrap(), vec!["first", "second"]);
}
