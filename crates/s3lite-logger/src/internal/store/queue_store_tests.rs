use super::{Key, QueueStore, Store, new_queue_store};
use std::io;
use std::path::{Path, PathBuf};

#[test]
fn a_missing_queue_file_releases_its_capacity() {
    let directory = QueueDirectory::new();
    let queue = directory.store(1, ".log");
    let old_key = queue.put("pending event".to_owned()).unwrap();
    std::fs::remove_file(directory.path().join(old_key.string())).unwrap();

    assert_missing(&queue, &old_key);

    assert!(queue.list_all().is_empty());
    let replacement = queue.put("new event".to_owned()).unwrap();
    assert_eq!(queue.get_value(&replacement).unwrap(), "new event");
}

#[test]
fn an_empty_queue_file_is_discarded_after_a_restart() {
    let directory = QueueDirectory::new();
    let queue = directory.store(1, ".log");
    let key = queue.put("pending event".to_owned()).unwrap();
    let path = directory.path().join(key.string());
    std::fs::write(&path, []).unwrap();
    let reopened = directory.store(1, ".log");
    assert_eq!(reopened.list_all(), [key.clone()]);

    assert_missing(&reopened, &key);

    assert!(!path.exists());
    assert_eq!(reopened.length(), 0);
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
