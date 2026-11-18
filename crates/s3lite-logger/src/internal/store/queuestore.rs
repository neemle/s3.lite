//! PORT OF go-src/internal/store/queuestore.go (350 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use serde::de::DeserializeOwned;
use std::path::PathBuf;

// "github.com/klauspost/compress/s2" -> placeholder vendor module.
// TODO(port): assumes s2::Encode(&[u8]) -> Vec<u8> and s2::Decode(&[u8]) -> Result<Vec<u8>> (dst arg dropped).
use s3lite_s2 as s2;

pub(crate) const DEFAULT_LIMIT: u64 = 100000; // Default store limit.
pub(crate) const DEFAULT_EXT: &str = ".unknown";
pub(crate) const COMPRESS_EXT: &str = ".snappy";

// errLimitExceeded error is sent when the maximum limit is reached.
// (errors.New("the maximum store limit reached"))
pub const ERR_LIMIT_EXCEEDED: &str = "the maximum store limit reached";

// os.IsNotExist
fn is_not_exist(err: &Error) -> bool {
    s3lite_errkit::find::<_, std::io::Error>(&err).is_some_and(|io_error| io_error.kind() == std::io::ErrorKind::NotFound)
}

// QueueStore - Filestore for persisting items.
pub struct QueueStore<I> {
    // sync.RWMutex embedded in Go; here it wraps the entries map it protects.
    entries: parking_lot::RwLock<HashMap<String, i64>>, // key -> modtime as unix nano
    entry_limit: u64,
    directory: String,
    file_ext: String,
    _marker: std::marker::PhantomData<fn() -> I>,
}

fn unix_nano(time: SystemTime) -> i64 {
    match time.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(elapsed) => elapsed.as_nanos() as i64,
        Err(before_epoch) => -(before_epoch.duration().as_nanos() as i64),
    }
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

impl<I: Serialize + DeserializeOwned + Send + Sync> QueueStore<I> {
    // multiWrite - writes an item to the directory.
    pub(crate) fn multi_write(&self, entries: &mut HashMap<String, i64>, key: Key, items: &Vec<I>) -> Result<()> {
        let mut buffer: Vec<u8> = Vec::new(); // bytebufferpool.Get()

        // enc := jsoniter.ConfigCompatibleWithStandardLibrary.NewEncoder(buf)
        for i in 0..items.len() {
            // Encoder.Encode appends a newline after each value
            serde_json::to_writer(&mut buffer, &items[i])?;
            buffer.push(b'\n');
        }

        let path = PathBuf::from(&self.directory).join(key.string());
        // TODO(port): file mode 0o770
        let error = if key.compress {
            std::fs::write(&path, s2::encode_value(&buffer))
        } else {
            std::fs::write(&path, &buffer)
        };

        buffer.clear();
        error?;

        // Increment the item count.
        entries.insert(key.string(), unix_nano(SystemTime::now()));

        Ok(())
    }

    // write - writes an item to the directory.
    pub fn write(&self, entries: &mut HashMap<String, i64>, key: Key, item: &I) -> Result<()> {
        // Marshals the item.
        let event_data = serde_json::to_vec(item)?;
        self.write_bytes(entries, key, &event_data)
    }

    // writeBytes - writes bytes to the directory.
    pub fn write_bytes(&self, entries: &mut HashMap<String, i64>, key: Key, bytes: &[u8]) -> Result<()> {
        let path = PathBuf::from(&self.directory).join(key.string());

        // TODO(port): file mode 0o770
        let error = if key.compress {
            std::fs::write(&path, s2::encode_value(bytes))
        } else {
            std::fs::write(&path, bytes)
        };

        error?;
        // Increment the item count.
        entries.insert(key.string(), unix_nano(SystemTime::now()));
        Ok(())
    }

    // lockless call
    pub fn del(&self, entries: &mut HashMap<String, i64>, key: Key) -> Result<()> {
        let error = std::fs::remove_file(PathBuf::from(&self.directory).join(key.string()));

        // Delete as entry no matter the result
        entries.remove(&key.string());

        error.map_err(|remove_error| anyhow!(remove_error))
    }

    // list will read all entries from disk.
    // Entries are returned sorted by modtime, oldest first.
    // Underlying entry list in store is *not* updated.
    pub fn list(&self) -> Result<Vec<std::fs::DirEntry>> {
        let mut files: Vec<std::fs::DirEntry> = std::fs::read_dir(&self.directory)?.filter_map(std::result::Result::ok).collect();

        // Sort the entries.
        files.sort_by(|left, right| {
            let less = |i: &std::fs::DirEntry, j: &std::fs::DirEntry| -> bool {
                let ii = match i.metadata() {
                    Ok(ii) => ii,
                    Err(_) => return false,
                };
                let ji = match j.metadata() {
                    Ok(ji) => ji,
                    Err(_) => return true,
                };
                ii.modified().unwrap_or(SystemTime::UNIX_EPOCH) < ji.modified().unwrap_or(SystemTime::UNIX_EPOCH)
            };
            if less(left, right) {
                std::cmp::Ordering::Less
            } else if less(right, left) {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        });

        Ok(files)
    }
}

impl<I: Serialize + DeserializeOwned + Send + Sync> Store<I> for QueueStore<I> {
    // Open - Creates the directory if not present.
    fn open(&self) -> Result<()> {
        let mut entries = self.entries.write();

        // TODO(port): os.MkdirAll mode 0o770
        std::fs::create_dir_all(&self.directory)?;

        let files = self.list()?;

        for file in files {
            if file.file_type().is_ok_and(|kind| kind.is_dir()) {
                continue;
            }
            if let Ok(file_info) = file.metadata() {
                entries.insert(
                    file.file_name().to_string_lossy().to_string(),
                    unix_nano(file_info.modified().unwrap_or(SystemTime::UNIX_EPOCH)),
                );
            }
        }

        Ok(())
    }

    // Delete - Remove the store directory from disk
    fn delete(&self) -> Result<()> {
        Ok(std::fs::remove_dir(&self.directory)?)
    }

    // PutMultiple - puts an item to the store.
    fn put_multiple(&self, items: Vec<I>) -> Result<Key> {
        // Generate a new UUID for the key.
        let uid = uuid::Uuid::new_v4();

        let mut entries = self.entries.write();
        if entries.len() as u64 >= self.entry_limit {
            return Err(anyhow!(ERR_LIMIT_EXCEEDED));
        }
        let key = Key {
            name: uid.to_string(),
            item_count: items.len() as i32,
            compress: true,
            extension: self.file_ext.clone(),
        };
        self.multi_write(&mut entries, key.clone(), &items)?;
        Ok(key)
    }

    // Put - puts an item to the store.
    fn put(&self, item: I) -> Result<Key> {
        let mut entries = self.entries.write();
        if entries.len() as u64 >= self.entry_limit {
            return Err(anyhow!(ERR_LIMIT_EXCEEDED));
        }
        // Generate a new UUID for the key.
        let uid = uuid::Uuid::new_v4();
        let key = Key {
            name: uid.to_string(),
            extension: self.file_ext.clone(),
            item_count: 1,
            ..Default::default()
        };
        self.write(&mut entries, key.clone(), &item)?;
        Ok(key)
    }

    // PutRaw - puts the raw bytes to the store
    fn put_raw(&self, bytes: Vec<u8>) -> Result<Key> {
        let mut entries = self.entries.write();
        if entries.len() as u64 >= self.entry_limit {
            return Err(anyhow!(ERR_LIMIT_EXCEEDED));
        }
        // Generate a new UUID for the key.
        let uid = uuid::Uuid::new_v4();
        let key = Key {
            name: uid.to_string(),
            extension: self.file_ext.clone(),
            ..Default::default()
        };
        self.write_bytes(&mut entries, key.clone(), &bytes)?;
        Ok(key)
    }

    // GetRaw - gets an item from the store.
    fn get_raw(&self, key: &Key) -> Result<Vec<u8>> {
        let guard = self.entries.read();

        let res: Result<Vec<u8>> = (|| {
            let raw = std::fs::read(PathBuf::from(&self.directory).join(key.string()))?;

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
            && !is_not_exist(err) {
                // Upon error we remove the entry.
                let _ = self.delete_key(key);
            }
        res
    }

    // Get - gets an item from the store.
    fn get_value(&self, key: &Key) -> Result<I> {
        // a file without any value (e.g. only blanks) is an error, Go would index out of range here
        self.get_multiple(key)?.into_iter().next().ok_or_else(|| anyhow!("no item in store entry {}", key.string()))
    }

    // GetMultiple will read the multi payload file and fetch the items
    fn get_multiple(&self, key: &Key) -> Result<Vec<I>> {
        let raw = self.get_raw(key)?;

        let mut items: Vec<I> = Vec::new();
        let decoder = serde_json::Deserializer::from_slice(&raw).into_iter::<I>();
        for item in decoder {
            let item = item?;
            items.push(item);
        }

        Ok(items)
    }

    // Del - Deletes an entry from the store.
    fn delete_key(&self, key: &Key) -> Result<()> {
        let mut entries = self.entries.write();
        self.del(&mut entries, key.clone())
    }

    // Len returns the entry count.
    fn length(&self) -> i32 {
        let entries = self.entries.read();
        let count = entries.len();
        count as i32
    }

    // List - lists all files registered in the store.
    fn list_all(&self) -> Vec<Key> {
        let entries_map = self.entries.read();

        let mut entries: Vec<String> = Vec::with_capacity(entries_map.len());
        for entry in entries_map.keys() {
            entries.push(entry.clone());
        }

        // Sort entries...
        entries.sort_by(|left, right| entries_map[left].cmp(&entries_map[right]));

        let mut keys: Vec<Key> = Vec::new();
        for i in 0..entries.len() {
            keys.push(parse_key(&entries[i]));
        }

        keys
    }
}
