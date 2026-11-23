use s3lite_logger::internal::store as store;
use crate::common::ctx;
use anyhow::Result;
use s3lite_logger::internal::store::{BatchConfig, Key, Store, StoreTarget, new_batch, new_queue_store};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use crate::store::item::Item;
use crate::store::dir::Dir;
use crate::store::file_an::open;
use crate::store::flaky::Flaky;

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
