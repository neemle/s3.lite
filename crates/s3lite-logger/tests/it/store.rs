//! `internal::store`: keys, the file-backed queue store, the batch and the replay loop.
use crate::common::ctx;
use anyhow::Result;
use s3lite_logger::internal::store::{self as store, Key, new_batch, new_queue_store, BatchConfig, Store, StoreTarget};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

static SEQ: AtomicUsize = AtomicUsize::new(0);

/// The value text that cannot be written.
const POISON: &str = "poison";

/// The one item type of every test: a generic store is measured per type, so a second type would be a second copy of
/// the code to cover. The value `POISON` cannot be serialized.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
struct Item(String);

impl From<&str> for Item {
    fn from(text: &str) -> Item {
        Item(text.to_string())
    }
}

impl PartialEq<&str> for Item {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

impl serde::Serialize for Item {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        if self.0 == POISON {
            return Err(serde::ser::Error::custom("cannot be written"));
        }
        serializer.serialize_str(&self.0)
    }
}

/// A fresh directory path (not yet created) that is removed on drop, whatever it holds.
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
        let _ = std::fs::remove_file(&self.0);
    }
}

fn open(d: &Dir, limit: u64) -> store::QueueStore<Item> {
    let s = new_queue_store::<Item>(d.path(), limit, ".test");
    s.open().unwrap();
    s
}

/// Writes a file the way an earlier run (or another tool) left it and returns its key.
fn plant(d: &Dir, file_name: &str, bytes: &[u8]) -> Key {
    std::fs::create_dir_all(&d.0).unwrap();
    std::fs::write(d.0.join(file_name), bytes).unwrap();
    store::parse_key(file_name)
}

#[test]
fn key_strings_carry_the_item_count_extension_and_compression() {
    let plain = Key { name: "abc".into(), extension: ".json".into(), item_count: 1, compress: false };
    assert_eq!(plain.string(), "abc.json");
    let multi = Key { name: "abc".into(), extension: ".json".into(), item_count: 3, compress: true };
    assert_eq!(multi.string(), "3:abc.json.snappy");
    assert_eq!(store::parse_key("3:abc.json.snappy"), multi);
    assert_eq!(store::parse_key("abc.json"), plain);
}

#[test]
fn parse_key_reads_the_count_the_extension_and_the_compression_independently() {
    let no_extension = store::parse_key("abc");
    assert_eq!((no_extension.name.as_str(), no_extension.extension.as_str(), no_extension.item_count, no_extension.compress), ("abc", "", 1, false));
    let two_dots = store::parse_key("a.b.c");
    assert_eq!((two_dots.name.as_str(), two_dots.extension.as_str()), ("a.b.c", ""), "only one dot separates the extension");
    let compressed_only = store::parse_key("abc.snappy");
    assert_eq!(
        (compressed_only.name.as_str(), compressed_only.extension.as_str(), compressed_only.compress),
        ("abc", "", true),
        "the suffix marks compression, what is left has no extension"
    );
    let not_a_number = store::parse_key("x:abc");
    assert_eq!((not_a_number.name.as_str(), not_a_number.item_count), ("x:abc", 0), "a non numeric prefix counts no item");
    let one_item_with_prefix = store::parse_key("1:abc.x");
    assert_eq!((one_item_with_prefix.name.as_str(), one_item_with_prefix.item_count), ("1:abc", 1), "a count of one is not a prefix");
    assert_eq!(store::parse_key("a:b:c").item_count, 1, "more than one colon is no count");
}

#[test]
fn put_get_list_and_del_round_trip_one_item() {
    let d = Dir::new();
    let s = open(&d, 10);
    let k = s.put("hello".into()).unwrap();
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
    let k = s.put_multiple(["a", "b", "c"].map(Item::from).to_vec()).unwrap();
    assert_eq!((k.item_count, k.compress), (3, true));
    assert_eq!(s.length(), 1, "one file, three items");
    assert_eq!(s.get_multiple(&k).unwrap(), vec!["a", "b", "c"]);
    assert_eq!(s.get_value(&k).unwrap(), "a", "Get returns the first item");
}

#[test]
fn the_default_limit_and_extension_apply_when_none_is_given() {
    let d = Dir::new();
    let s = new_queue_store::<Item>(d.path(), 0, "");
    s.open().unwrap();
    let k = s.put("x".into()).unwrap();
    assert_eq!(k.extension, ".unknown");
    assert!(d.0.join(k.string()).exists());
}

#[test]
fn the_entry_limit_is_enforced_for_every_put_variant() {
    let d = Dir::new();
    let s = open(&d, 2);
    s.put("1".into()).unwrap();
    s.put("2".into()).unwrap();
    for r in [s.put("3".into()).map(|_| ()), s.put_multiple(vec!["4".into()]).map(|_| ())] {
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
fn open_skips_directories_and_fails_where_the_directory_cannot_exist() {
    let d = Dir::new();
    std::fs::create_dir_all(d.0.join("subdirectory")).unwrap();
    let s = open(&d, 10);
    assert_eq!(s.length(), 0, "a directory is no entry");

    let under_a_file = Dir::new();
    std::fs::write(&under_a_file.0, b"not a directory").unwrap();
    let impossible = new_queue_store::<Item>(under_a_file.0.join("below").to_str().unwrap(), 10, ".test");
    assert!(impossible.open().is_err());
}

/// A store whose directory does not exist (it was never opened) reports the failing write.
#[test]
fn a_store_whose_directory_is_missing_fails_to_write_either_kind_of_entry() {
    let d = Dir::new();
    let s = new_queue_store::<Item>(d.path(), 10, ".test");
    assert!(s.put("x".into()).is_err());
    assert!(s.put_multiple(vec!["x".into()]).is_err());
    assert_eq!(s.length(), 0, "a failed write registers nothing");
}

#[test]
fn a_value_that_cannot_be_serialized_is_an_error_and_leaves_no_entry() {
    let d = Dir::new();
    let s = open(&d, 10);
    assert!(s.put(Item::from(POISON)).unwrap_err().to_string().contains("cannot be written"));
    assert!(s.put_multiple(vec![Item::from(POISON)]).unwrap_err().to_string().contains("cannot be written"));
    assert_eq!(s.length(), 0);
}

#[test]
fn deleting_an_entry_forgets_it_even_when_its_file_is_already_gone() {
    let d = Dir::new();
    let s = open(&d, 10);
    let k = s.put("x".into()).unwrap();
    std::fs::remove_file(d.0.join(k.string())).unwrap();
    assert!(s.delete_key(&k).is_err(), "the removal of the file is reported");
    assert_eq!(s.length(), 0, "the entry is forgotten anyway");
}

#[test]
fn raw_values_are_returned_as_stored() {
    let d = Dir::new();
    let key = plant(&d, "raw.test", b"\"raw\"");
    let s = open(&d, 10);
    assert_eq!(s.get_raw(&key).unwrap(), b"\"raw\"");
    assert_eq!(s.get_value(&key).unwrap(), "raw");
}

/// Go indexes the first decoded value and would panic on a file that holds no value; the port reports an error.
#[test]
fn a_file_without_any_item_is_an_error_not_a_panic() {
    let d = Dir::new();
    let key = plant(&d, "blank.test", b" \n");
    let s = open(&d, 10);
    let error = s.get_value(&key).unwrap_err();
    assert!(error.to_string().contains("no item"), "{error}");
    assert_eq!(s.length(), 1, "no item is not an I/O failure: the file stays");
}

#[test]
fn a_corrupt_file_is_an_error_and_stays_for_inspection() {
    let d = Dir::new();
    let key = plant(&d, "corrupt.test", b"{not json");
    let s = open(&d, 10);
    assert!(s.get_value(&key).is_err());
    assert_eq!(s.length(), 1, "a parse error keeps the file for inspection");
    let missing = Key { name: "gone".into(), extension: ".test".into(), item_count: 1, compress: true };
    assert!(s.get_raw(&missing).is_err());
}

#[test]
fn an_empty_file_counts_as_missing_and_is_kept() {
    let d = Dir::new();
    let key = plant(&d, "empty.test", b"");
    let s = open(&d, 10);
    let error = s.get_raw(&key).unwrap_err();
    assert!(error.downcast_ref::<std::io::Error>().is_some_and(|io| io.kind() == std::io::ErrorKind::NotFound));
    assert_eq!(s.length(), 1);
}

#[test]
fn a_compressed_file_that_does_not_decode_is_removed_from_the_store() {
    let d = Dir::new();
    let key = plant(&d, "2:garbage.test.snappy", b"definitely not a block");
    let s = open(&d, 10);
    assert_eq!(s.length(), 1);
    assert!(s.get_multiple(&key).is_err());
    assert_eq!(s.length(), 0, "an entry that cannot be read is dropped");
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
async fn send_items_stops_when_cancelled_while_waiting_for_a_key() {
    let target = Arc::new(Flaky { fail_first: 0, calls: AtomicUsize::new(0), sent: Default::default() });
    let log: store::Logger = Arc::new(|_c, _e, _id, _| {});
    let (_sender, receiver) = tokio::sync::mpsc::channel::<Key>(1);
    let done = tokio_util::sync::CancellationToken::new();
    let t: Arc<dyn StoreTarget> = target.clone();
    let task = tokio::spawn(store::send_items(t, receiver, done.clone(), log));
    done.cancel();
    task.await.unwrap();
    assert_eq!(target.calls.load(Ordering::SeqCst), 0);
}

#[tokio::test(start_paused = true)]
async fn replay_items_lists_the_store_again_after_every_retry_interval() {
    let d = Dir::new();
    let s: Arc<dyn Store<Item>> = Arc::new(open(&d, 10));
    let k = s.put("v".into()).unwrap();
    let done = tokio_util::sync::CancellationToken::new();
    let mut receiver = store::replay_items(s.clone(), done.clone());
    assert_eq!(receiver.recv().await.unwrap(), k);
    assert_eq!(receiver.recv().await.unwrap(), k, "an unremoved key is offered again after the retry interval");
    done.cancel();
    while receiver.recv().await.is_some() {}
}

#[tokio::test(start_paused = true)]
async fn replay_items_stops_when_cancelled_while_a_key_is_waiting_to_be_taken() {
    let d = Dir::new();
    let s: Arc<dyn Store<Item>> = Arc::new(open(&d, 10));
    s.put("one".into()).unwrap();
    s.put("two".into()).unwrap();
    let done = tokio_util::sync::CancellationToken::new();
    let mut receiver = store::replay_items(s.clone(), done.clone());
    // the channel holds one key: the second one blocks the replay until it is cancelled
    tokio::time::sleep(Duration::from_millis(10)).await;
    done.cancel();
    tokio::time::sleep(Duration::from_millis(10)).await; // the replay sees the cancel while its channel is still full
    assert!(receiver.recv().await.is_some());
    assert!(receiver.recv().await.is_none(), "the replay ended and dropped its sender");
}

#[tokio::test(start_paused = true)]
async fn stream_items_hands_every_stored_key_to_the_target() {
    let d = Dir::new();
    let s: Arc<dyn Store<Item>> = Arc::new(open(&d, 10));
    let k = s.put("v".into()).unwrap();
    let target = Arc::new(Flaky { fail_first: 0, calls: AtomicUsize::new(0), sent: Default::default() });
    let done = tokio_util::sync::CancellationToken::new();
    let log: store::Logger = Arc::new(|_c, _e, _id, _| {});
    let t: Arc<dyn StoreTarget> = target.clone();
    store::stream_items(s, t, done.clone(), log);
    while target.sent.lock().is_empty() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(*target.sent.lock(), vec![k.string()]);
    done.cancel();
    tokio::time::sleep(Duration::from_millis(10)).await; // the streaming task ends
}

#[test]
fn a_full_batch_without_a_store_rejects_new_items() {
    let b = new_batch::<Item>(BatchConfig { limit: 2, store: None, commit_timeout: Duration::ZERO, log: None });
    b.add_entry("1".into()).unwrap();
    b.add_entry("2".into()).unwrap();
    assert_eq!(b.add_entry("3".into()).unwrap_err().to_string(), store::ERR_BATCH_FULL);
    assert_eq!(b.length(), 2);
    // Go dereferences the nil store here and panics; there is nothing to persist, so closing succeeds
    b.close().unwrap();
}

#[test]
fn a_full_batch_is_committed_to_the_store_and_close_commits_the_rest() {
    let d = Dir::new();
    let s: Arc<dyn Store<Item>> = Arc::new(open(&d, 10));
    let b = new_batch::<Item>(BatchConfig { limit: 2, store: Some(s.clone()), commit_timeout: Duration::from_hours(1), log: None });
    for i in 0..3 {
        b.add_entry(Item(format!("item{i}"))).unwrap();
    }
    assert_eq!((b.length(), s.length()), (1, 1), "two items were committed as one entry when the third arrived");
    b.close().unwrap();
    assert_eq!(s.length(), 2);
    let all: Vec<Item> = s.list_all().iter().flat_map(|k| s.get_multiple(k).unwrap()).collect();
    assert_eq!(all, vec!["item0", "item1", "item2"]);
}

#[test]
fn closing_an_empty_batch_commits_nothing() {
    let d = Dir::new();
    let s: Arc<dyn Store<Item>> = Arc::new(open(&d, 10));
    let b = new_batch::<Item>(BatchConfig { limit: 2, store: Some(s.clone()), commit_timeout: Duration::from_hours(1), log: None });
    b.close().unwrap();
    assert_eq!(s.length(), 0);
}

#[test]
fn a_single_pending_item_is_committed_as_a_plain_entry() {
    let d = Dir::new();
    let s: Arc<dyn Store<Item>> = Arc::new(open(&d, 10));
    let b = new_batch::<Item>(BatchConfig { limit: 5, store: Some(s.clone()), commit_timeout: Duration::from_hours(1), log: None });
    b.add_entry("only".into()).unwrap();
    b.close().unwrap();
    let keys = s.list_all();
    assert_eq!(keys.len(), 1);
    assert_eq!((keys[0].item_count, keys[0].compress), (1, false));
}

#[test]
fn the_committer_stores_pending_items_every_timeout_and_reports_failures() {
    let d = Dir::new();
    let s: Arc<dyn Store<Item>> = Arc::new(open(&d, 10));
    let b = new_batch::<Item>(BatchConfig { limit: 5, store: Some(s.clone()), commit_timeout: Duration::from_millis(10), log: None });
    b.add_entry("a".into()).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while s.length() == 0 {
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
    b.close().unwrap();
}

#[test]
fn a_full_batch_whose_store_fails_hands_its_items_to_the_store_anyway() {
    let missing = Dir::new();
    let broken: Arc<dyn Store<Item>> = Arc::new(new_queue_store::<Item>(missing.path(), 10, ".test"));
    let b = new_batch::<Item>(BatchConfig { limit: 2, store: Some(broken), commit_timeout: Duration::from_hours(1), log: None });
    b.add_entry("a".into()).unwrap();
    b.add_entry("b".into()).unwrap();
    assert!(b.add_entry("c".into()).is_err());
    assert_eq!(b.length(), 0, "the failed commit took the items out of the batch");
    b.close().unwrap();
}

#[test]
fn the_store_error_says_the_target_is_not_connected() {
    assert_eq!(store::StoreError::NotConnected.to_string(), "not connected to target server/service");
}
