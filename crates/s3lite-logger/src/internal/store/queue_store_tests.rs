use super::{DEFAULT_EXT, ERR_LIMIT_EXCEEDED, Key, QueueStore, Store, new_queue_store, parse_key};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

#[test]
fn a_missing_queue_file_keeps_its_entry_and_its_capacity() {
    let directory = QueueDirectory::new();
    let queue = directory.store(1, ".log");
    let old_key = queue.put("pending event".to_owned()).unwrap();
    std::fs::remove_file(directory.path().join(old_key.string())).unwrap();

    assert_missing(&queue, &old_key);

    assert_eq!(queue.list_all(), [old_key]);
    assert!(queue.put("new event".to_owned()).is_err(), "the entry still holds the only slot");
}

#[test]
fn an_empty_queue_file_is_reported_missing_and_kept_after_a_restart() {
    let directory = QueueDirectory::new();
    let queue = directory.store(1, ".log");
    let key = queue.put("pending event".to_owned()).unwrap();
    let path = directory.path().join(key.string());
    std::fs::write(&path, []).unwrap();
    let reopened = directory.store(1, ".log");
    assert_eq!(reopened.list_all(), [key.clone()]);

    assert_missing(&reopened, &key);

    assert!(path.exists());
    assert_eq!(reopened.length(), 1);
}

#[test]
fn the_queue_preserves_batches_and_defaults_across_restarts() {
    let directory = QueueDirectory::new();
    let queue = directory.store(0, "");
    let single = queue.put("sent once".to_owned()).unwrap();
    let messages = ["first", "second"].map(str::to_owned).to_vec();
    let batch = queue.put_multiple(messages.clone()).unwrap();
    assert_eq!(single.extension, DEFAULT_EXT);
    assert_eq!(single.item_count, 1);
    assert!(!single.compress);
    assert_eq!(batch.extension, DEFAULT_EXT);
    assert_eq!(batch.item_count, 2);
    assert!(batch.compress);
    assert_eq!(parse_key(&batch.string()), batch);
    assert_eq!(queue.get_raw(&batch).unwrap(), b"\"first\"\n\"second\"\n");
    drop(queue);

    let queue = directory.store(0, "");
    assert_eq!(queue.length(), 2);
    assert_eq!(queue.get_value(&single).unwrap(), "sent once");
    assert_eq!(queue.get_multiple(&batch).unwrap(), messages);
}

#[test]
fn the_queue_uses_file_times_and_skips_nested_directories_on_open() {
    let directory = QueueDirectory::new();
    let queue = directory.store(8, ".log");
    let newer = queue.put("newer".to_owned()).unwrap();
    let older = queue.put("older".to_owned()).unwrap();
    set_modified(&directory, &newer, 20);
    set_modified(&directory, &older, 10);
    let nested = directory.path().join("nested");
    std::fs::create_dir(&nested).unwrap();
    std::fs::write(nested.join("outside-queue.log"), "nested").unwrap();

    let queue = directory.store(8, ".log");
    assert_eq!(queue.list_all(), [older, newer]);
}

#[test]
fn full_queue_rejects_the_next_batch_and_accepts_it_after_deletion() {
    let directory = QueueDirectory::new();
    let queue = directory.store(1, ".log");
    let existing = queue.put("first".to_owned()).unwrap();

    let error = queue.put_multiple(vec!["second".to_owned()]).unwrap_err();
    assert_eq!(error.to_string(), ERR_LIMIT_EXCEEDED);
    assert_eq!(queue.list_all(), [existing.clone()]);
    queue.delete_key(&existing).unwrap();
    assert!(!directory.path().join(existing.string()).exists());

    let accepted = queue.put_multiple(vec!["second".to_owned()]).unwrap();
    assert_eq!(queue.get_value(&accepted).unwrap(), "second");
}

#[test]
fn reopening_reports_an_occupied_queue_path() {
    let directory = QueueDirectory::new();
    let occupied = directory.path().join("occupied");
    std::fs::write(&occupied, "untouched").unwrap();
    let queue = new_queue_store::<String>(&occupied.to_string_lossy(), 1, ".log");

    assert!(queue.open().unwrap_err().downcast_ref::<io::Error>().is_some());
    assert_eq!(std::fs::read_to_string(occupied).unwrap(), "untouched");
    assert_eq!(queue.length(), 0);
}

#[test]
fn invalid_compression_removes_the_unreadable_queue_record() {
    let directory = QueueDirectory::new();
    let queue = directory.store(1, ".log");
    let key = queue
        .put_multiple(vec!["first".to_owned(), "second".to_owned()])
        .unwrap();
    let path = directory.path().join(key.string());
    std::fs::write(&path, b"invalid framing").unwrap();

    assert!(queue.get_multiple(&key).is_err());
    assert!(!path.exists());
    assert!(queue.list_all().is_empty());
}

#[test]
fn queue_reports_empty_malformed_and_missing_payloads_at_the_read_boundary() {
    let directory = QueueDirectory::new();
    let queue = directory.store(1, ".log");
    let key = queue.put("pending event".to_owned()).unwrap();
    let path = directory.path().join(key.string());
    std::fs::write(&path, b" \n\t").unwrap();
    let missing_value = queue.get_value(&key).unwrap_err();
    assert!(missing_value.to_string().contains("no item in store entry"));

    std::fs::write(&path, b"{malformed JSON").unwrap();
    assert!(queue.get_multiple(&key).unwrap_err().downcast_ref::<serde_json::Error>().is_some());
    std::fs::remove_file(path).unwrap();
    assert_eq!(queue.get_value(&key).unwrap_err().downcast_ref::<io::Error>().unwrap().kind(), io::ErrorKind::NotFound);
    assert_eq!(queue.list_all(), [key], "a file that is gone does not remove its entry");
}

#[test]
fn queue_writes_report_invalid_json_values_full_capacity_and_an_inaccessible_spool() {
    // JSON object keys must serialize as strings. Empty maps of this type are still valid records.
    type Map = BTreeMap<Vec<u8>, String>;
    let directory = QueueDirectory::new();
    let spool = directory.path().join("spool");
    let queue = new_queue_store::<Map>(&spool.to_string_lossy(), 2, ".log");
    queue.open().unwrap();
    let invalid = Map::from([(vec![0xff], "metadata with a byte key".into())]);
    assert!(queue.put(invalid.clone()).unwrap_err().downcast_ref::<serde_json::Error>().is_some());
    assert!(queue.put_multiple(vec![invalid]).unwrap_err().downcast_ref::<serde_json::Error>().is_some());
    assert!(queue.list_all().is_empty());

    let first = queue.put(Map::new()).unwrap();
    let second = queue.put_multiple(vec![Map::new(), Map::new()]).unwrap();
    assert_eq!(queue.put(Map::new()).unwrap_err().to_string(), ERR_LIMIT_EXCEEDED);
    assert_eq!(queue.put_multiple(vec![Map::new()]).unwrap_err().to_string(), ERR_LIMIT_EXCEEDED);
    queue.delete_key(&first).unwrap();
    queue.delete_key(&second).unwrap();
    std::fs::remove_dir(&spool).unwrap();
    std::fs::write(&spool, b"queue directory was replaced").unwrap();

    assert!(queue.put(Map::new()).unwrap_err().downcast_ref::<io::Error>().is_some());
    assert!(queue.put_multiple(vec![Map::new()]).unwrap_err().downcast_ref::<io::Error>().is_some());
    assert!(queue.list_all().is_empty());
}

#[test]
fn an_older_queue_file_with_dots_retains_its_complete_name() {
    let key = parse_key("archived.events.log");

    assert_eq!(key.name, "archived.events.log");
    assert!(key.extension.is_empty());
    assert_eq!(key.string(), "archived.events.log");
}

fn set_modified(directory: &QueueDirectory, key: &Key, seconds_after_epoch: u64) {
    std::fs::OpenOptions::new()
        .write(true)
        .open(directory.path().join(key.string()))
        .unwrap()
        .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds_after_epoch))
        .unwrap();
}

#[test]
fn queued_entries_and_their_directories_are_closed_to_other_users() {
    use std::os::unix::fs::PermissionsExt;
    let directory = QueueDirectory::new();
    let spool = directory.path().join("spool");
    let events = spool.join("events");
    let queue = new_queue_store::<String>(&events.to_string_lossy(), 8, ".log");
    queue.open().unwrap();

    let single = queue.put("sent once".to_owned()).unwrap();
    let batch = queue.put_multiple(vec!["first".to_owned()]).unwrap();

    let entries = [single, batch].map(|key| events.join(key.string()));
    for path in [spool, events.clone()].iter().chain(&entries) {
        let mode = std::fs::metadata(path).unwrap().permissions().mode();
        assert_eq!(mode & 0o007, 0, "{} is open to other users: {mode:o}", path.display());
        assert_eq!(mode & 0o600, 0o600, "{} is closed to its owner: {mode:o}", path.display());
    }
}

fn assert_missing(queue: &QueueStore<String>, key: &Key) {
    let error = queue.get_raw(key).unwrap_err();
    assert_eq!(
        error.downcast_ref::<io::Error>().unwrap().kind(),
        io::ErrorKind::NotFound
    );
}

struct QueueDirectory(PathBuf);

impl QueueDirectory {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("s3lite-logger-queue-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn store(&self, limit: u64, extension: &str) -> QueueStore<String> {
        let queue = new_queue_store(&self.0.to_string_lossy(), limit, extension);
        queue.open().unwrap();
        queue
    }
}

impl Drop for QueueDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn deleting_an_entry_whose_file_is_not_there_reports_it() {
    let directory = QueueDirectory::new();
    let queue = directory.store(1, ".log");
    queue.open().unwrap();

    let error = queue.delete_key(&parse_key("never-stored.log")).unwrap_err();

    assert_eq!(error.downcast_ref::<io::Error>().unwrap().kind(), io::ErrorKind::NotFound);
}
