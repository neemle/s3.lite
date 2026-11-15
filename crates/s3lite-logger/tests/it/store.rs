//! `internal::store`: keys, the file-backed queue store, the batch and the replay loop.
use crate::common::ctx;
use anyhow::Result;
use s3lite_logger::internal::store::{self as store, Key, NewBatch, NewQueueStore, BatchConfig, Store, StoreTarget};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

static SEQ: AtomicUsize = AtomicUsize::new(0);

/// A fresh directory path (not yet created) that is removed on drop.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Dir {
        let n = SEQ.fetch_add(1, Ordering::SeqCst);
        Dir(std::env::temp_dir().join(format!("s3lite-logger-store-{}-{}", std::process::id(), n)))
    }
    fn path(&self) -> &str {
        self.0.to_str().unwrap()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open(d: &Dir, limit: u64) -> store::QueueStore<String> {
    let s = NewQueueStore::<String>(d.path(), limit, ".test");
    s.Open().unwrap();
    s
}

#[test]
fn key_strings_carry_the_item_count_extension_and_compression() {
    let plain = Key { Name: "abc".into(), Extension: ".json".into(), ItemCount: 1, Compress: false };
    assert_eq!(plain.String(), "abc.json");
    let multi = Key { Name: "abc".into(), Extension: ".json".into(), ItemCount: 3, Compress: true };
    assert_eq!(multi.String(), "3:abc.json.snappy");
    assert_eq!(store::parseKey("3:abc.json.snappy"), multi);
    assert_eq!(store::parseKey("abc.json"), plain);
    let (n, err) = store::getItemCount("x:abc");
    assert_eq!(n, 0);
    assert!(err.is_some(), "a non numeric prefix is an error");
    assert_eq!(store::getItemCount("abc").0, 1);
}

#[test]
fn put_get_list_and_del_round_trip_one_item() {
    let d = Dir::new();
    let s = open(&d, 10);
    let k = s.Put("hello".to_string()).unwrap();
    assert_eq!((k.ItemCount, k.Compress, k.Extension.as_str()), (1, false, ".test"));
    assert_eq!(s.Len(), 1);
    assert_eq!(s.Get(&k).unwrap(), "hello");
    assert_eq!(s.List(), vec![k.clone()]);
    s.Del(&k).unwrap();
    assert_eq!((s.Len(), s.List().len()), (0, 0));
    assert!(s.Get(&k).is_err(), "the file is gone");
}

#[test]
fn several_items_are_stored_compressed_in_one_file() {
    let d = Dir::new();
    let s = open(&d, 10);
    let k = s.PutMultiple(vec!["a".to_string(), "b".to_string(), "c".to_string()]).unwrap();
    assert_eq!((k.ItemCount, k.Compress), (3, true));
    assert_eq!(s.Len(), 1, "one file, three items");
    assert_eq!(s.GetMultiple(&k).unwrap(), vec!["a", "b", "c"]);
    assert_eq!(s.Get(&k).unwrap(), "a", "Get returns the first item");
}

#[test]
fn raw_values_are_stored_as_given() {
    let d = Dir::new();
    let s = open(&d, 10);
    let k = s.PutRaw(b"\"raw\"".to_vec()).unwrap();
    assert_eq!(s.GetRaw(&k).unwrap(), b"\"raw\"");
    assert_eq!(s.Get(&k).unwrap(), "raw");
}

#[test]
fn the_entry_limit_is_enforced_for_every_put_variant() {
    let d = Dir::new();
    let s = open(&d, 2);
    s.Put("1".into()).unwrap();
    s.Put("2".into()).unwrap();
    for r in [s.Put("3".into()).map(|_| ()), s.PutMultiple(vec!["4".into()]).map(|_| ()), s.PutRaw(vec![1]).map(|_| ())] {
        assert_eq!(r.unwrap_err().to_string(), store::errLimitExceeded);
    }
    assert_eq!(s.Len(), 2);
}

#[test]
fn open_picks_up_the_entries_of_an_earlier_run_oldest_first() {
    let d = Dir::new();
    let first = open(&d, 10);
    let k1 = first.Put("one".into()).unwrap();
    std::thread::sleep(Duration::from_millis(30));
    let k2 = first.Put("two".into()).unwrap();
    let second = open(&d, 10);
    assert_eq!(second.Len(), 2);
    assert_eq!(second.List(), vec![k1, k2]);
}

#[test]
fn delete_removes_only_an_empty_directory() {
    let d = Dir::new();
    let s = open(&d, 10);
    let k = s.Put("x".into()).unwrap();
    assert!(s.Delete().is_err(), "a directory with entries stays");
    s.Del(&k).unwrap();
    s.Delete().unwrap();
    assert!(!d.0.exists());
}

/// Go indexes the first decoded value and would panic on a file that holds no value; the port reports an error.
#[test]
fn a_file_without_any_item_is_an_error_not_a_panic() {
    let d = Dir::new();
    let s = open(&d, 10);
    let k = s.PutRaw(b" \n".to_vec()).unwrap();
    let err = s.Get(&k).unwrap_err();
    assert!(err.to_string().contains("no item"), "{err}");
}

#[test]
fn a_corrupt_file_is_an_error_and_stays_for_inspection() {
    let d = Dir::new();
    let s = open(&d, 10);
    let k = s.PutRaw(b"{not json".to_vec()).unwrap();
    assert!(s.Get(&k).is_err());
    assert_eq!(s.Len(), 1, "a parse error keeps the file for inspection");
    let missing = Key { Name: "gone".into(), Extension: ".test".into(), ItemCount: 1, Compress: true };
    assert!(s.GetRaw(&missing).is_err());
}

#[test]
fn a_full_batch_without_a_store_rejects_new_items() {
    let b = NewBatch::<i32>(BatchConfig { Limit: 2, Store: None, CommitTimeout: Duration::ZERO, Log: None });
    b.Add(1).unwrap();
    b.Add(2).unwrap();
    assert_eq!(b.Add(3).unwrap_err().to_string(), store::ErrBatchFull);
    assert_eq!(b.Len(), 2);
    // Go dereferences the nil store here and panics; there is nothing to persist, so closing succeeds
    b.Close().unwrap();
}

#[test]
fn a_full_batch_is_committed_to_the_store_and_close_commits_the_rest() {
    let d = Dir::new();
    let s: Arc<dyn Store<String>> = Arc::new(open(&d, 10));
    let b = NewBatch::<String>(BatchConfig { Limit: 2, Store: Some(s.clone()), CommitTimeout: Duration::from_secs(3600), Log: None });
    for i in 0..3 {
        b.Add(format!("item{i}")).unwrap();
    }
    assert_eq!((b.Len(), s.Len()), (1, 1), "two items were committed as one entry when the third arrived");
    b.Close().unwrap();
    assert_eq!(s.Len(), 2);
    let all: Vec<String> = s.List().iter().flat_map(|k| s.GetMultiple(k).unwrap()).collect();
    assert_eq!(all, vec!["item0", "item1", "item2"]);
}

struct Flaky {
    fail_first: usize,
    calls: AtomicUsize,
    sent: parking_lot::Mutex<Vec<String>>,
}

impl StoreTarget for Flaky {
    fn Name(&self) -> String {
        "flaky".into()
    }
    fn SendFromStore(&self, key: Key) -> Result<()> {
        if self.calls.fetch_add(1, Ordering::SeqCst) < self.fail_first {
            anyhow::bail!("target offline");
        }
        self.sent.lock().push(key.String());
        Ok(())
    }
}

#[tokio::test(start_paused = true)]
async fn send_items_retries_a_key_until_the_target_takes_it() {
    let target = Arc::new(Flaky { fail_first: 2, calls: AtomicUsize::new(0), sent: Default::default() });
    let logged = Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
    let l2 = logged.clone();
    let log: store::logger = Arc::new(move |_c, e, id, _| l2.lock().push(format!("{}: {}", id, e.unwrap())));
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    let done = tokio_util::sync::CancellationToken::new();
    let t: Arc<dyn StoreTarget> = target.clone();
    let task = tokio::spawn(store::sendItems(t, rx, done.clone(), log));
    let key = Key { Name: "k1".into(), Extension: ".x".into(), ItemCount: 1, Compress: false };
    tx.send(key).await.unwrap();
    drop(tx);
    task.await.unwrap();
    assert_eq!(target.calls.load(Ordering::SeqCst), 3);
    assert_eq!(*target.sent.lock(), vec!["k1.x"]);
    let logged = logged.lock();
    assert_eq!(logged.len(), 2, "each failure is logged");
    assert!(logged[0].contains("unable to send log entry to 'flaky' err 'target offline'"));
    let _ = ctx();
}

#[tokio::test(start_paused = true)]
async fn send_items_stops_when_cancelled_while_a_key_cannot_be_sent() {
    let target = Arc::new(Flaky { fail_first: usize::MAX, calls: AtomicUsize::new(0), sent: Default::default() });
    let log: store::logger = Arc::new(|_c, _e, _id, _| {});
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    let done = tokio_util::sync::CancellationToken::new();
    let t: Arc<dyn StoreTarget> = target.clone();
    let task = tokio::spawn(store::sendItems(t, rx, done.clone(), log));
    tx.send(Key::default()).await.unwrap();
    tokio::time::sleep(Duration::from_secs(7)).await;
    done.cancel();
    task.await.unwrap();
    assert!(target.calls.load(Ordering::SeqCst) >= 2, "retried with the back-off before the cancel");
    assert!(target.sent.lock().is_empty());
}

#[tokio::test(start_paused = true)]
async fn replay_items_lists_the_store_again_after_every_retry_interval() {
    let d = Dir::new();
    let s: Arc<dyn Store<String>> = Arc::new(open(&d, 10));
    let k = s.Put("v".into()).unwrap();
    let done = tokio_util::sync::CancellationToken::new();
    let log: store::logger = Arc::new(|_c, _e, _id, _| {});
    let mut rx = store::replayItems(s.clone(), done.clone(), log, "id".into());
    assert_eq!(rx.recv().await.unwrap(), k);
    assert_eq!(rx.recv().await.unwrap(), k, "an unremoved key is offered again after the retry interval");
    done.cancel();
    while rx.recv().await.is_some() {}
}
