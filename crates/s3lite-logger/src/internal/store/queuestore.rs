#![warn(unused_must_use)]
use crate::internal::store::store::{Key, Store, parse_key};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::Serialize;
use std::collections::HashMap;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::time::SystemTime;

use serde::de::DeserializeOwned;
use std::path::{Path, PathBuf};

// "github.com/klauspost/compress/s2" -> placeholder vendor module.
// TODO(port): assumes s2::Encode(&[u8]) -> Vec<u8> and s2::Decode(&[u8]) -> Result<Vec<u8>> (dst arg dropped).
use s3lite_s2 as s2;

pub(crate) const DEFAULT_LIMIT: u64 = 100000; // Default store limit.
pub(crate) const DEFAULT_EXT: &str = ".unknown";
pub(crate) const COMPRESS_EXT: &str = ".snappy";

// errLimitExceeded error is sent when the maximum limit is reached.
// (errors.New("the maximum store limit reached"))
pub const ERR_LIMIT_EXCEEDED: &str = "the maximum store limit reached";

const STORE_MODE: u32 = 0o770;

// os.IsNotExist
fn is_not_exist(err: &Error) -> bool {
    s3lite_errkit::find::<_, std::io::Error>(&err).is_some_and(|io_error| io_error.kind() == std::io::ErrorKind::NotFound)
}

// QueueStore - Filestore for persisting items.
pub struct QueueStore<I> {
    // sync.RWMutex embedded in the reference; here it wraps the entries map it protects.
    entries: parking_lot::RwLock<HashMap<String, i64>>, // key -> modtime as unix nano
    entry_limit: u64,
    directory: String,
    file_ext: String,
    _marker: std::marker::PhantomData<fn() -> I>,
}

// The modification time as nanoseconds since the epoch (the store orders its entries by it; earlier times count as 0).
fn unix_nano(time: SystemTime) -> i64 {
    time.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_nanos() as i64)
}

fn write_entry_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true).mode(STORE_MODE);
    options.open(path)?.write_all(bytes)
}

// NewQueueStore - Creates an instance for QueueStore.
pub fn new_queue_store<I>(directory: &str, mut limit: u64, mut ext: &str) -> QueueStore<I> {
    if limit == 0 {
        limit = DEFAULT_LIMIT;
    }

    if ext == "" {
        ext = DEFAULT_EXT;
    }

    QueueStore {
        directory: directory.to_string(),
        entry_limit: limit,
        file_ext: ext.to_string(),
        entries: parking_lot::RwLock::new(HashMap::with_capacity(limit as usize)),
        _marker: std::marker::PhantomData,
    }
}

impl<I> QueueStore<I> {
    fn path_of(&self, key: &Key) -> PathBuf {
        PathBuf::from(&self.directory).join(key.string())
    }

    // The store refuses new entries once it holds `entry_limit` of them.
    fn check_room(&self, entries: &HashMap<String, i64>) -> Result<()> {
        if entries.len() as u64 >= self.entry_limit {
            return Err(anyhow!(ERR_LIMIT_EXCEEDED));
        }
        Ok(())
    }

    // A fresh key (new UUID) for an entry of `item_count` items.
    fn new_key(&self, item_count: i32, compress: bool) -> Key {
        Key { name: uuid::Uuid::new_v4().to_string(), extension: self.file_ext.clone(), item_count, compress }
    }

    // writeBytes - writes bytes to the directory (s2 compressed when the key says so) and registers the entry.
    fn write_bytes(&self, entries: &mut HashMap<String, i64>, key: &Key, bytes: &[u8]) -> Result<()> {
        if key.compress {
            write_entry_file(&self.path_of(key), &s2::encode_value(bytes))?;
        } else {
            write_entry_file(&self.path_of(key), bytes)?;
        }
        // Increment the item count.
        entries.insert(key.string(), unix_nano(SystemTime::now()));
        Ok(())
    }
}

impl<I: Serialize + DeserializeOwned + Send + Sync> Store<I> for QueueStore<I> {
    // Open - Creates the directory if not present and picks up the entries of an earlier run.
    fn open(&self) -> Result<()> {
        let mut entries = self.entries.write();

        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true).mode(STORE_MODE);
        let files = builder.create(&self.directory).and_then(|()| std::fs::read_dir(&self.directory))?;

        for file in files.filter_map(std::result::Result::ok) {
            if file.file_type().is_ok_and(|kind| kind.is_dir()) {
                continue;
            }
            // a file whose time cannot be read counts as the oldest
            let modified = file.metadata().and_then(|file_info| file_info.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
            entries.insert(file.file_name().to_string_lossy().to_string(), unix_nano(modified));
        }

        Ok(())
    }

    // PutMultiple - puts an item to the store.
    fn put_multiple(&self, items: Vec<I>) -> Result<Key> {
        let mut entries = self.entries.write();
        self.check_room(&entries)?;
        let key = self.new_key(items.len() as i32, true);

        // One JSON value per line.
        let mut buffer: Vec<u8> = Vec::new();
        for item in &items {
            serde_json::to_writer(&mut buffer, item)?;
            buffer.push(b'\n');
        }
        self.write_bytes(&mut entries, &key, &buffer)?;
        Ok(key)
    }

    // Put - puts an item to the store.
    fn put(&self, item: I) -> Result<Key> {
        let mut entries = self.entries.write();
        self.check_room(&entries)?;
        let key = self.new_key(1, false);
        self.write_bytes(&mut entries, &key, &serde_json::to_vec(&item)?)?;
        Ok(key)
    }

    // GetRaw - gets an item from the store.
    fn get_raw(&self, key: &Key) -> Result<Vec<u8>> {
        let guard = self.entries.read();

        let res: Result<Vec<u8>> = (|| {
            let raw = std::fs::read(self.path_of(key))?;

            if raw.is_empty() {
                return Err(anyhow!(std::io::Error::from(std::io::ErrorKind::NotFound)));
            }

            if key.compress {
                return s2::decode_value(&raw);
            }

            Ok(raw)
        })();

        // defer: RUnlock, then on error remove the entry
        drop(guard);
        if let Err(err) = &res
            && !is_not_exist(err)
        {
            // Upon error we remove the entry.
            let _ = self.delete_key(key);
        }
        res
    }

    // Get - gets an item from the store.
    fn get_value(&self, key: &Key) -> Result<I> {
        // a file without any value (e.g. only blanks) is an error, the reference would index out of
        // range here
        self.get_multiple(key)?.into_iter().next().ok_or_else(|| anyhow!("no item in store entry {}", key.string()))
    }

    // GetMultiple will read the multi payload file and fetch the items
    fn get_multiple(&self, key: &Key) -> Result<Vec<I>> {
        let raw = self.get_raw(key)?;
        Ok(serde_json::Deserializer::from_slice(&raw).into_iter::<I>().collect::<std::result::Result<Vec<I>, _>>()?)
    }

    // Del - Deletes an entry from the store (the entry is forgotten whatever the removal of its file returns).
    fn delete_key(&self, key: &Key) -> Result<()> {
        let mut entries = self.entries.write();
        let removed = std::fs::remove_file(self.path_of(key));
        entries.remove(&key.string());
        Ok(removed?)
    }

    // Len returns the entry count.
    fn length(&self) -> i32 {
        self.entries.read().len() as i32
    }

    // List - lists all files registered in the store, oldest first.
    fn list_all(&self) -> Vec<Key> {
        let entries = self.entries.read();
        let mut listed: Vec<(&String, &i64)> = entries.iter().collect();
        listed.sort_by(|left, right| (left.1, left.0).cmp(&(right.1, right.0)));
        listed.into_iter().map(|(name, _)| parse_key(name)).collect()
    }
}

#[cfg(test)]
#[path = "queue_store_tests.rs"]
mod tests;
