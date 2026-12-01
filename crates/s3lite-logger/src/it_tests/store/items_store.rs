use crate::internal::store as store;
use crate::internal::store::{BatchConfig, Store, StoreTarget, new_batch, new_queue_store};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use crate::it_tests::store::item::Item;
use crate::it_tests::store::dir::Dir;
use crate::it_tests::store::file_an::open;
use crate::it_tests::store::flaky::Flaky;
use std::collections::BTreeMap;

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
async fn replay_items_lists_the_store_again_after_every_retry_interval() {
    let dir = Dir::new();
    let other_dir: Arc<dyn Store<Item>> = Arc::new(open(&dir, 10));
    let k = other_dir.put("v".into()).unwrap();
    let done = tokio_util::sync::CancellationToken::new();
    let mut receiver = store::replay_items(other_dir.clone(), done.clone());
    assert_eq!(receiver.recv().await.unwrap(), k);
    assert_eq!(receiver.recv().await.unwrap(), k, "an unremoved key is offered again after the retry interval");
    done.cancel();
    while receiver.recv().await.is_some() {}
}

#[tokio::test(start_paused = true)]
async fn replay_items_stops_when_cancelled_while_a_key_is_waiting_to_be_taken() {
    let dir = Dir::new();
    let other_dir: Arc<dyn Store<Item>> = Arc::new(open(&dir, 10));
    other_dir.put("one".into()).unwrap();
    other_dir.put("two".into()).unwrap();
    let done = tokio_util::sync::CancellationToken::new();
    let mut receiver = store::replay_items(other_dir.clone(), done.clone());
    // the channel holds one key: the second one blocks the replay until it is cancelled
    tokio::time::sleep(Duration::from_millis(10)).await;
    done.cancel();
    tokio::time::sleep(Duration::from_millis(10)).await; // the replay sees the cancel while its channel is still full
    assert!(receiver.recv().await.is_some());
    assert!(receiver.recv().await.is_none(), "the replay ended and dropped its sender");
}

#[tokio::test(start_paused = true)]
async fn stream_items_hands_every_stored_key_to_the_target() {
    let dir = Dir::new();
    let other_dir: Arc<dyn Store<Item>> = Arc::new(open(&dir, 10));
    let k = other_dir.put("v".into()).unwrap();
    let target = Arc::new(Flaky { fail_first: 0, calls: AtomicUsize::new(0), sent: Default::default() });
    let done = tokio_util::sync::CancellationToken::new();
    let log: store::Logger = Arc::new(|_c, _e, _id, _| {});
    let test_target: Arc<dyn StoreTarget> = target.clone();
    store::stream_items(other_dir, test_target, done.clone(), log);
    while target.sent.lock().is_empty() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(*target.sent.lock(), vec![k.string()]);
    done.cancel();
    tokio::time::sleep(Duration::from_millis(10)).await; // the streaming task ends
}

#[tokio::test(start_paused = true)]
async fn strict_unit_stream_items_sends_memory_keys_once_and_stops_after_cancel() {
    let memory = Arc::new(MemoryStore::default());
    memory.put("first".into()).unwrap();
    memory.put("second".into()).unwrap();
    let store: Arc<dyn Store<Item>> = memory;
    let target = Arc::new(Flaky { fail_first: 0, calls: AtomicUsize::new(0), sent: Default::default() });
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
    let target = Arc::new(Flaky { fail_first: 10, calls: AtomicUsize::new(0), sent: Default::default() });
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
fn a_full_batch_without_a_store_rejects_new_items() {
    let batch = new_batch::<Item>(BatchConfig { limit: 2, store: None, commit_timeout: Duration::ZERO, log: None });
    batch.add_entry("1".into()).unwrap();
    batch.add_entry("2".into()).unwrap();
    assert_eq!(batch.add_entry("3".into()).unwrap_err().to_string(), store::ERR_BATCH_FULL);
    assert_eq!(batch.length(), 2);
    // Go dereferences the nil store here and panics; there is nothing to persist, so closing succeeds
    batch.close().unwrap();
}

#[test]
fn a_full_batch_is_committed_to_the_store_and_close_commits_the_rest() {
    let dir = Dir::new();
    let other_dir: Arc<dyn Store<Item>> = Arc::new(open(&dir, 10));
    let batch = new_batch::<Item>(BatchConfig { limit: 2, store: Some(other_dir.clone()), commit_timeout: Duration::from_hours(1), log: None });
    for i in 0..3 {
        batch.add_entry(Item(format!("item{i}"))).unwrap();
    }
    assert_eq!((batch.length(), other_dir.length()), (1, 1), "two items were committed as one entry when the third arrived");
    batch.close().unwrap();
    assert_eq!(other_dir.length(), 2);
    let all: Vec<Item> = other_dir.list_all().iter().flat_map(|k| other_dir.get_multiple(k).unwrap()).collect();
    assert_eq!(all, vec!["item0", "item1", "item2"]);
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
fn strict_unit_batch_can_resubmit_items_after_a_failed_multi_item_write() {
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
    assert_eq!(batch.length(), 0);
    assert!(memory.list_all().is_empty());

    batch.add_entry("first".into()).unwrap();
    batch.add_entry("second".into()).unwrap();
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

#[test]
fn closing_an_empty_batch_commits_nothing() {
    let dir = Dir::new();
    let other_dir: Arc<dyn Store<Item>> = Arc::new(open(&dir, 10));
    let batch = new_batch::<Item>(BatchConfig { limit: 2, store: Some(other_dir.clone()), commit_timeout: Duration::from_hours(1), log: None });
    batch.close().unwrap();
    assert_eq!(other_dir.length(), 0);
}

#[test]
fn a_single_pending_item_is_committed_as_a_plain_entry() {
    let dir = Dir::new();
    let other_dir: Arc<dyn Store<Item>> = Arc::new(open(&dir, 10));
    let batch = new_batch::<Item>(BatchConfig { limit: 5, store: Some(other_dir.clone()), commit_timeout: Duration::from_hours(1), log: None });
    batch.add_entry("only".into()).unwrap();
    batch.close().unwrap();
    let keys = other_dir.list_all();
    assert_eq!(keys.len(), 1);
    assert_eq!((keys[0].item_count, keys[0].compress), (1, false));
}

#[test]
fn the_committer_stores_pending_items_every_timeout_and_reports_failures() {
    let dir = Dir::new();
    let other_dir: Arc<dyn Store<Item>> = Arc::new(open(&dir, 10));
    let batch = new_batch::<Item>(BatchConfig { limit: 5, store: Some(other_dir.clone()), commit_timeout: Duration::from_millis(10), log: None });
    batch.add_entry("a".into()).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while other_dir.length() == 0 {
        assert!(std::time::Instant::now() < deadline, "the committer never stored the item");
        std::thread::sleep(Duration::from_millis(5));
    }

    // a store that cannot write: the committer logs each failure, and works without a logger too
    let missing = Dir::new();
    let broken: Arc<dyn Store<Item>> = Arc::new(new_queue_store::<Item>(missing.path(), 10, ".test"));
    let logged = Arc::new(AtomicUsize::new(0));
    let counter = logged.clone();
    let log: store::Logger = Arc::new(move |_ctx, error, _id, _kinds| {
        assert!(error.is_some());
        counter.fetch_add(1, Ordering::SeqCst);
    });
    let logging = new_batch::<Item>(BatchConfig { limit: 5, store: Some(broken.clone()), commit_timeout: Duration::from_millis(10), log: Some(log) });
    logging.add_entry("x".into()).unwrap();
    let silent = new_batch::<Item>(BatchConfig { limit: 5, store: Some(broken), commit_timeout: Duration::from_millis(10), log: None });
    silent.add_entry("y".into()).unwrap();
    while logged.load(Ordering::SeqCst) == 0 {
        assert!(std::time::Instant::now() < deadline, "the failure was never logged");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(logging.close().is_err(), "the last commit fails too");
    assert!(silent.close().is_err());
    batch.close().unwrap();
}

#[test]
fn a_full_batch_whose_store_fails_hands_its_items_to_the_store_anyway() {
    let missing = Dir::new();
    let broken: Arc<dyn Store<Item>> = Arc::new(new_queue_store::<Item>(missing.path(), 10, ".test"));
    let batch = new_batch::<Item>(BatchConfig { limit: 2, store: Some(broken), commit_timeout: Duration::from_hours(1), log: None });
    batch.add_entry("a".into()).unwrap();
    batch.add_entry("b".into()).unwrap();
    assert!(batch.add_entry("c".into()).is_err());
    assert_eq!(batch.length(), 0, "the failed commit took the items out of the batch");
    batch.close().unwrap();
}

#[test]
fn the_store_error_says_the_target_is_not_connected() {
    assert_eq!(store::StoreError::NotConnected.to_string(), "not connected to target server/service");
}
