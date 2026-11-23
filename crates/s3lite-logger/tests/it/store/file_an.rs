use s3lite_logger::internal::store as store;
use crate::common::ctx;
use anyhow::Result;
use s3lite_logger::internal::store::{BatchConfig, Key, Store, StoreTarget, new_batch, new_queue_store};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use crate::store::constants::POISON;
use crate::store::item::Item;
use crate::store::dir::Dir;
use crate::store::flaky::Flaky;

pub(super) fn open(dir: &Dir, limit: u64) -> store::QueueStore<Item> {
    let queue_store = new_queue_store::<Item>(dir.path(), limit, ".test");
    queue_store.open().unwrap();
    queue_store
}

/// Writes a file the way an earlier run (or another tool) left it and returns its key.
fn plant(dir: &Dir, file_name: &str, bytes: &[u8]) -> Key {
    std::fs::create_dir_all(&dir.0).unwrap();
    std::fs::write(dir.0.join(file_name), bytes).unwrap();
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
    let dir = Dir::new();
    let queue_store = open(&dir, 10);
    let k = queue_store.put("hello".into()).unwrap();
    assert_eq!((k.item_count, k.compress, k.extension.as_str()), (1, false, ".test"));
    assert_eq!(queue_store.length(), 1);
    assert_eq!(queue_store.get_value(&k).unwrap(), "hello");
    assert_eq!(queue_store.list_all(), vec![k.clone()]);
    queue_store.delete_key(&k).unwrap();
    assert_eq!((queue_store.length(), queue_store.list_all().len()), (0, 0));
    assert!(queue_store.get_value(&k).is_err(), "the file is gone");
}

#[test]
fn several_items_are_stored_compressed_in_one_file() {
    let dir = Dir::new();
    let queue_store = open(&dir, 10);
    let k = queue_store.put_multiple(["a", "b", "c"].map(Item::from).to_vec()).unwrap();
    assert_eq!((k.item_count, k.compress), (3, true));
    assert_eq!(queue_store.length(), 1, "one file, three items");
    assert_eq!(queue_store.get_multiple(&k).unwrap(), vec!["a", "b", "c"]);
    assert_eq!(queue_store.get_value(&k).unwrap(), "a", "Get returns the first item");
}

#[test]
fn the_default_limit_and_extension_apply_when_none_is_given() {
    let dir = Dir::new();
    let queue_store = new_queue_store::<Item>(dir.path(), 0, "");
    queue_store.open().unwrap();
    let k = queue_store.put("x".into()).unwrap();
    assert_eq!(k.extension, ".unknown");
    assert!(dir.0.join(k.string()).exists());
}

#[test]
fn the_entry_limit_is_enforced_for_every_put_variant() {
    let dir = Dir::new();
    let queue_store = open(&dir, 2);
    queue_store.put("1".into()).unwrap();
    queue_store.put("2".into()).unwrap();
    for item in [queue_store.put("3".into()).map(|_| ()), queue_store.put_multiple(vec!["4".into()]).map(|_| ())] {
        assert_eq!(item.unwrap_err().to_string(), store::ERR_LIMIT_EXCEEDED);
    }
    assert_eq!(queue_store.length(), 2);
}

#[test]
fn open_picks_up_the_entries_of_an_earlier_run_oldest_first() {
    let dir = Dir::new();
    let first = open(&dir, 10);
    let k1 = first.put("one".into()).unwrap();
    std::thread::sleep(Duration::from_millis(30));
    let k2 = first.put("two".into()).unwrap();
    let second = open(&dir, 10);
    assert_eq!(second.length(), 2);
    assert_eq!(second.list_all(), vec![k1, k2]);
}

#[test]
fn open_skips_directories_and_fails_where_the_directory_cannot_exist() {
    let dir = Dir::new();
    std::fs::create_dir_all(dir.0.join("subdirectory")).unwrap();
    let queue_store = open(&dir, 10);
    assert_eq!(queue_store.length(), 0, "a directory is no entry");

    let under_a_file = Dir::new();
    std::fs::write(&under_a_file.0, b"not a directory").unwrap();
    let impossible = new_queue_store::<Item>(under_a_file.0.join("below").to_str().unwrap(), 10, ".test");
    assert!(impossible.open().is_err());
}

/// A store whose directory does not exist (it was never opened) reports the failing write.
#[test]
fn a_store_whose_directory_is_missing_fails_to_write_either_kind_of_entry() {
    let dir = Dir::new();
    let queue_store = new_queue_store::<Item>(dir.path(), 10, ".test");
    assert!(queue_store.put("x".into()).is_err());
    assert!(queue_store.put_multiple(vec!["x".into()]).is_err());
    assert_eq!(queue_store.length(), 0, "a failed write registers nothing");
}

#[test]
fn a_value_that_cannot_be_serialized_is_an_error_and_leaves_no_entry() {
    let dir = Dir::new();
    let queue_store = open(&dir, 10);
    assert!(queue_store.put(Item::from(POISON)).unwrap_err().to_string().contains("cannot be written"));
    assert!(queue_store.put_multiple(vec![Item::from(POISON)]).unwrap_err().to_string().contains("cannot be written"));
    assert_eq!(queue_store.length(), 0);
}

#[test]
fn deleting_an_entry_forgets_it_even_when_its_file_is_already_gone() {
    let dir = Dir::new();
    let queue_store = open(&dir, 10);
    let k = queue_store.put("x".into()).unwrap();
    std::fs::remove_file(dir.0.join(k.string())).unwrap();
    assert!(queue_store.delete_key(&k).is_err(), "the removal of the file is reported");
    assert_eq!(queue_store.length(), 0, "the entry is forgotten anyway");
}

#[test]
fn raw_values_are_returned_as_stored() {
    let dir = Dir::new();
    let key = plant(&dir, "raw.test", b"\"raw\"");
    let queue_store = open(&dir, 10);
    assert_eq!(queue_store.get_raw(&key).unwrap(), b"\"raw\"");
    assert_eq!(queue_store.get_value(&key).unwrap(), "raw");
}

/// Go indexes the first decoded value and would panic on a file that holds no value; the port reports an error.
#[test]
fn a_file_without_any_item_is_an_error_not_a_panic() {
    let dir = Dir::new();
    let key = plant(&dir, "blank.test", b" \n");
    let queue_store = open(&dir, 10);
    let error = queue_store.get_value(&key).unwrap_err();
    assert!(error.to_string().contains("no item"), "{error}");
    assert_eq!(queue_store.length(), 1, "no item is not an I/O failure: the file stays");
}

#[test]
fn a_corrupt_file_is_an_error_and_stays_for_inspection() {
    let dir = Dir::new();
    let key = plant(&dir, "corrupt.test", b"{not json");
    let queue_store = open(&dir, 10);
    assert!(queue_store.get_value(&key).is_err());
    assert_eq!(queue_store.length(), 1, "a parse error keeps the file for inspection");
    let missing = Key { name: "gone".into(), extension: ".test".into(), item_count: 1, compress: true };
    assert!(queue_store.get_raw(&missing).is_err());
}

#[test]
fn an_empty_file_counts_as_missing_and_is_kept() {
    let dir = Dir::new();
    let key = plant(&dir, "empty.test", b"");
    let queue_store = open(&dir, 10);
    let error = queue_store.get_raw(&key).unwrap_err();
    assert!(error.downcast_ref::<std::io::Error>().is_some_and(|io| io.kind() == std::io::ErrorKind::NotFound));
    assert_eq!(queue_store.length(), 1);
}

#[test]
fn a_compressed_file_that_does_not_decode_is_removed_from_the_store() {
    let dir = Dir::new();
    let key = plant(&dir, "2:garbage.test.snappy", b"definitely not a block");
    let queue_store = open(&dir, 10);
    assert_eq!(queue_store.length(), 1);
    assert!(queue_store.get_multiple(&key).is_err());
    assert_eq!(queue_store.length(), 0, "an entry that cannot be read is dropped");
}

#[tokio::test(start_paused = true)]
async fn send_items_retries_a_key_until_the_target_takes_it() {
    let target = Arc::new(Flaky { fail_first: 2, calls: AtomicUsize::new(0), sent: Default::default() });
    let logged = Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
    let l2 = logged.clone();
    let log: store::Logger = Arc::new(move |_c, entry, id, _| l2.lock().push(format!("{}: {}", id, entry.unwrap())));
    let (sender, receiver) = tokio::sync::mpsc::channel(1);
    let done = tokio_util::sync::CancellationToken::new();
    let test_target: Arc<dyn StoreTarget> = target.clone();
    let task = tokio::spawn(store::send_items(test_target, receiver, done.clone(), log));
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
    let test_target: Arc<dyn StoreTarget> = target.clone();
    let task = tokio::spawn(store::send_items(test_target, receiver, done.clone(), log));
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
    let test_target: Arc<dyn StoreTarget> = target.clone();
    let task = tokio::spawn(store::send_items(test_target, receiver, done.clone(), log));
    done.cancel();
    task.await.unwrap();
    assert_eq!(target.calls.load(Ordering::SeqCst), 0);
}
