use super::*;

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
