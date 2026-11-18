//! `internal::store`: keys, the file-backed queue store, the batch and the replay loop.
use crate::common::ctx;
use anyhow::Result;
use s3lite_logger::internal::store::{self as store, Key, new_batch, new_queue_store, BatchConfig, Store, StoreTarget};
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
    let s = new_queue_store::<String>(d.path(), limit, ".test");
    s.open().unwrap();
    s
}

#[test]
fn key_strings_carry_the_item_count_extension_and_compression() {
    let plain = Key { name: "abc".into(), extension: ".json".into(), item_count: 1, compress: false };
    assert_eq!(plain.string(), "abc.json");
    let multi = Key { name: "abc".into(), extension: ".json".into(), item_count: 3, compress: true };
    assert_eq!(multi.string(), "3:abc.json.snappy");
    assert_eq!(store::parse_key("3:abc.json.snappy"), multi);
    assert_eq!(store::parse_key("abc.json"), plain);
    let (n, error) = store::get_item_count("x:abc");
    assert_eq!(n, 0);
    assert!(error.is_some(), "a non numeric prefix is an error");
    assert_eq!(store::get_item_count("abc").0, 1);
}

#[test]
fn put_get_list_and_del_round_trip_one_item() {
    let d = Dir::new();
    let s = open(&d, 10);
    let k = s.put("hello".to_string()).unwrap();
    assert_eq!((k.item_count, k.compress, k.extension.as_str()), (1, false, ".test"));
    assert_eq!(s.length(), 1);
    assert_eq!(s.get_value(&k).unwrap(), "hello");
    assert_eq!(s.list_all(), vec![k.clone()]);
    s.delete_key(&k).unwrap();
    assert_eq!((s.length(), s.list_all().len()), (0, 0));
    assert!(s.get_value(&k).is_err(), "the file is gone");
}

#[test]
fn several_items_are_stored_compressed_in_one_file() {
    let d = Dir::new();
    let s = open(&d, 10);
    let k = s.put_multiple(vec!["a".to_string(), "b".to_string(), "c".to_string()]).unwrap();
    assert_eq!((k.item_count, k.compress), (3, true));
    assert_eq!(s.length(), 1, "one file, three items");
    assert_eq!(s.get_multiple(&k).unwrap(), vec!["a", "b", "c"]);
    assert_eq!(s.get_value(&k).unwrap(), "a", "Get returns the first item");
}

#[test]
fn raw_values_are_stored_as_given() {
    let d = Dir::new();
    let s = open(&d, 10);
    let k = s.put_raw(b"\"raw\"".to_vec()).unwrap();
    assert_eq!(s.get_raw(&k).unwrap(), b"\"raw\"");
    assert_eq!(s.get_value(&k).unwrap(), "raw");
}

#[test]
fn the_entry_limit_is_enforced_for_every_put_variant() {
    let d = Dir::new();
    let s = open(&d, 2);
    s.put("1".into()).unwrap();
    s.put("2".into()).unwrap();
    for r in [s.put("3".into()).map(|_| ()), s.put_multiple(vec!["4".into()]).map(|_| ()), s.put_raw(vec![1]).map(|_| ())] {
        assert_eq!(r.unwrap_err().to_string(), store::ERR_LIMIT_EXCEEDED);
    }
    assert_eq!(s.length(), 2);
}

#[test]
fn open_picks_up_the_entries_of_an_earlier_run_oldest_first() {
    let d = Dir::new();
    let first = open(&d, 10);
    let k1 = first.put("one".into()).unwrap();
    std::thread::sleep(Duration::from_millis(30));
    let k2 = first.put("two".into()).unwrap();
    let second = open(&d, 10);
    assert_eq!(second.length(), 2);
    assert_eq!(second.list_all(), vec![k1, k2]);
}

#[test]
fn delete_removes_only_an_empty_directory() {
    let d = Dir::new();
    let s = open(&d, 10);
    let k = s.put("x".into()).unwrap();
    assert!(s.delete().is_err(), "a directory with entries stays");
    s.delete_key(&k).unwrap();
    s.delete().unwrap();
    assert!(!d.0.exists());
}

/// Go indexes the first decoded value and would panic on a file that holds no value; the port reports an error.
#[test]
fn a_file_without_any_item_is_an_error_not_a_panic() {
    let d = Dir::new();
    let s = open(&d, 10);
    let k = s.put_raw(b" \n".to_vec()).unwrap();
    let error = s.get_value(&k).unwrap_err();
    assert!(error.to_string().contains("no item"), "{error}");
}

#[test]
fn a_corrupt_file_is_an_error_and_stays_for_inspection() {
    let d = Dir::new();
    let s = open(&d, 10);
    let k = s.put_raw(b"{not json".to_vec()).unwrap();
    assert!(s.get_value(&k).is_err());
    assert_eq!(s.length(), 1, "a parse error keeps the file for inspection");
    let missing = Key { name: "gone".into(), extension: ".test".into(), item_count: 1, compress: true };
    assert!(s.get_raw(&missing).is_err());
}

#[test]
fn a_full_batch_without_a_store_rejects_new_items() {
    let b = new_batch::<i32>(BatchConfig { limit: 2, store: None, commit_timeout: Duration::ZERO, log: None });
    b.add_entry(1).unwrap();
    b.add_entry(2).unwrap();
    assert_eq!(b.add_entry(3).unwrap_err().to_string(), store::ERR_BATCH_FULL);
    assert_eq!(b.length(), 2);
    // Go dereferences the nil store here and panics; there is nothing to persist, so closing succeeds
    b.close().unwrap();
}

#[test]
fn a_full_batch_is_committed_to_the_store_and_close_commits_the_rest() {
    let d = Dir::new();
    let s: Arc<dyn Store<String>> = Arc::new(open(&d, 10));
    let b = new_batch::<String>(BatchConfig { limit: 2, store: Some(s.clone()), commit_timeout: Duration::from_hours(1), log: None });
    for i in 0..3 {
        b.add_entry(format!("item{i}")).unwrap();
    }
    assert_eq!((b.length(), s.length()), (1, 1), "two items were committed as one entry when the third arrived");
    b.close().unwrap();
    assert_eq!(s.length(), 2);
    let all: Vec<String> = s.list_all().iter().flat_map(|k| s.get_multiple(k).unwrap()).collect();
    assert_eq!(all, vec!["item0", "item1", "item2"]);
}

struct Flaky {
    fail_first: usize,
    calls: AtomicUsize,
    sent: parking_lot::Mutex<Vec<String>>,
}

impl StoreTarget for Flaky {
    fn name(&self) -> String {
        "flaky".into()
    }
    fn send_from_store(&self, key: Key) -> Result<()> {
        if self.calls.fetch_add(1, Ordering::SeqCst) < self.fail_first {
            anyhow::bail!("target offline");
        }
        self.sent.lock().push(key.string());
        Ok(())
    }
}

#[tokio::test(start_paused = true)]
async fn send_items_retries_a_key_until_the_target_takes_it() {
    let target = Arc::new(Flaky { fail_first: 2, calls: AtomicUsize::new(0), sent: Default::default() });
    let logged = Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
    let l2 = logged.clone();
    let log: store::Logger = Arc::new(move |_c, e, id, _| l2.lock().push(format!("{}: {}", id, e.unwrap())));
    let (sender, receiver) = tokio::sync::mpsc::channel(1);
    let done = tokio_util::sync::CancellationToken::new();
    let t: Arc<dyn StoreTarget> = target.clone();
    let task = tokio::spawn(store::send_items(t, receiver, done.clone(), log));
    let key = Key { name: "k1".into(), extension: ".x".into(), item_count: 1, compress: false };
    sender.send(key).await.unwrap();
    drop(sender);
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
    let log: store::Logger = Arc::new(|_c, _e, _id, _| {});
    let (sender, receiver) = tokio::sync::mpsc::channel(1);
    let done = tokio_util::sync::CancellationToken::new();
    let t: Arc<dyn StoreTarget> = target.clone();
    let task = tokio::spawn(store::send_items(t, receiver, done.clone(), log));
    sender.send(Key::default()).await.unwrap();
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
    let k = s.put("v".into()).unwrap();
    let done = tokio_util::sync::CancellationToken::new();
    let log: store::Logger = Arc::new(|_c, _e, _id, _| {});
    let mut receiver = store::replay_items(s.clone(), done.clone(), log, "id".into());
    assert_eq!(receiver.recv().await.unwrap(), k);
    assert_eq!(receiver.recv().await.unwrap(), k, "an unremoved key is offered again after the retry interval");
    done.cancel();
    while receiver.recv().await.is_some() {}
}
