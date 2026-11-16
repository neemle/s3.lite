//! PORT OF go-src/internal/store/queuestore.go (350 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use serde::de::DeserializeOwned;
use std::path::PathBuf;

// "github.com/klauspost/compress/s2" -> placeholder vendor module.
// TODO(port): assumes s2::Encode(&[u8]) -> Vec<u8> and s2::Decode(&[u8]) -> Result<Vec<u8>> (dst arg dropped).
use crate::vendor::s2;

pub const defaultLimit: u64 = 100000; // Default store limit.
pub const defaultExt: &str = ".unknown";
pub const compressExt: &str = ".snappy";

// errLimitExceeded error is sent when the maximum limit is reached.
// (errors.New("the maximum store limit reached"))
pub const errLimitExceeded: &str = "the maximum store limit reached";

// os.IsNotExist
fn isNotExist(err: &Error) -> bool {
    match s3lite_errkit::find::<_, std::io::Error>(&err) {
        Some(e) => e.kind() == std::io::ErrorKind::NotFound,
        None => false,
    }
}

// QueueStore - Filestore for persisting items.
pub struct QueueStore<I> {
    // sync.RWMutex embedded in Go; here it wraps the entries map it protects.
    entries: parking_lot::RwLock<HashMap<String, i64>>, // key -> modtime as unix nano
    entryLimit: u64,
    directory: String,
    fileExt: String,
    _marker: std::marker::PhantomData<fn() -> I>,
}

fn unixNano(t: SystemTime) -> i64 {
    match t.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(d) => d.as_nanos() as i64,
        Err(e) => -(e.duration().as_nanos() as i64),
    }
}

// NewQueueStore - Creates an instance for QueueStore.
pub fn NewQueueStore<I>(directory: &str, mut limit: u64, mut ext: &str) -> QueueStore<I> {
    if limit == 0 {
        limit = defaultLimit;
    }

    if ext == "" {
        ext = defaultExt;
    }

    QueueStore {
        directory: directory.to_string(),
        entryLimit: limit,
        fileExt: ext.to_string(),
        entries: parking_lot::RwLock::new(HashMap::with_capacity(limit as usize)),
        _marker: std::marker::PhantomData,
    }
}

impl<I: Serialize + DeserializeOwned + Send + Sync> QueueStore<I> {
    // multiWrite - writes an item to the directory.
    pub fn multiWrite(&self, entries: &mut HashMap<String, i64>, key: Key, items: &Vec<I>) -> Result<()> {
        let mut buf: Vec<u8> = Vec::new(); // bytebufferpool.Get()

        // enc := jsoniter.ConfigCompatibleWithStandardLibrary.NewEncoder(buf)
        for i in 0..items.len() {
            // Encoder.Encode appends a newline after each value
            serde_json::to_writer(&mut buf, &items[i])?;
            buf.push(b'\n');
        }

        let path = PathBuf::from(&self.directory).join(key.String());
        // TODO(port): file mode 0o770
        let err = if key.Compress {
            std::fs::write(&path, s2::Encode(&buf))
        } else {
            std::fs::write(&path, &buf)
        };

        buf.clear();
        err?;

        // Increment the item count.
        entries.insert(key.String(), unixNano(SystemTime::now()));

        Ok(())
    }

    // write - writes an item to the directory.
    pub fn write(&self, entries: &mut HashMap<String, i64>, key: Key, item: &I) -> Result<()> {
        // Marshals the item.
        let eventData = serde_json::to_vec(item)?;
        self.writeBytes(entries, key, &eventData)
    }

    // writeBytes - writes bytes to the directory.
    pub fn writeBytes(&self, entries: &mut HashMap<String, i64>, key: Key, b: &[u8]) -> Result<()> {
        let path = PathBuf::from(&self.directory).join(key.String());

        // TODO(port): file mode 0o770
        let err = if key.Compress {
            std::fs::write(&path, s2::Encode(b))
        } else {
            std::fs::write(&path, b)
        };

        err?;
        // Increment the item count.
        entries.insert(key.String(), unixNano(SystemTime::now()));
        Ok(())
    }

    // lockless call
    pub fn del(&self, entries: &mut HashMap<String, i64>, key: Key) -> Result<()> {
        let err = std::fs::remove_file(PathBuf::from(&self.directory).join(key.String()));

        // Delete as entry no matter the result
        entries.remove(&key.String());

        err.map_err(|e| anyhow!(e))
    }

    // list will read all entries from disk.
    // Entries are returned sorted by modtime, oldest first.
    // Underlying entry list in store is *not* updated.
    pub fn list(&self) -> Result<Vec<std::fs::DirEntry>> {
        let mut files: Vec<std::fs::DirEntry> = std::fs::read_dir(&self.directory)?.filter_map(|e| e.ok()).collect();

        // Sort the entries.
        files.sort_by(|a, b| {
            let less = |i: &std::fs::DirEntry, j: &std::fs::DirEntry| -> bool {
                let ii = match i.metadata() {
                    Ok(m) => m,
                    Err(_) => return false,
                };
                let ji = match j.metadata() {
                    Ok(m) => m,
                    Err(_) => return true,
                };
                ii.modified().unwrap_or(SystemTime::UNIX_EPOCH) < ji.modified().unwrap_or(SystemTime::UNIX_EPOCH)
            };
            if less(a, b) {
                std::cmp::Ordering::Less
            } else if less(b, a) {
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
    fn Open(&self) -> Result<()> {
        let mut entries = self.entries.write();

        // TODO(port): os.MkdirAll mode 0o770
        std::fs::create_dir_all(&self.directory)?;

        let files = self.list()?;

        for file in files {
            if file.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                continue;
            }
            if let Ok(fi) = file.metadata() {
                entries.insert(
                    file.file_name().to_string_lossy().to_string(),
                    unixNano(fi.modified().unwrap_or(SystemTime::UNIX_EPOCH)),
                );
            }
        }

        Ok(())
    }

    // Delete - Remove the store directory from disk
    fn Delete(&self) -> Result<()> {
        Ok(std::fs::remove_dir(&self.directory)?)
    }

    // PutMultiple - puts an item to the store.
    fn PutMultiple(&self, items: Vec<I>) -> Result<Key> {
        // Generate a new UUID for the key.
        let uid = uuid::Uuid::new_v4();

        let mut entries = self.entries.write();
        if entries.len() as u64 >= self.entryLimit {
            return Err(anyhow!(errLimitExceeded));
        }
        let key = Key {
            Name: uid.to_string(),
            ItemCount: items.len() as i32,
            Compress: true,
            Extension: self.fileExt.clone(),
        };
        self.multiWrite(&mut entries, key.clone(), &items)?;
        Ok(key)
    }

    // Put - puts an item to the store.
    fn Put(&self, item: I) -> Result<Key> {
        let mut entries = self.entries.write();
        if entries.len() as u64 >= self.entryLimit {
            return Err(anyhow!(errLimitExceeded));
        }
        // Generate a new UUID for the key.
        let uid = uuid::Uuid::new_v4();
        let key = Key {
            Name: uid.to_string(),
            Extension: self.fileExt.clone(),
            ItemCount: 1,
            ..Default::default()
        };
        self.write(&mut entries, key.clone(), &item)?;
        Ok(key)
    }

    // PutRaw - puts the raw bytes to the store
    fn PutRaw(&self, b: Vec<u8>) -> Result<Key> {
        let mut entries = self.entries.write();
        if entries.len() as u64 >= self.entryLimit {
            return Err(anyhow!(errLimitExceeded));
        }
        // Generate a new UUID for the key.
        let uid = uuid::Uuid::new_v4();
        let key = Key {
            Name: uid.to_string(),
            Extension: self.fileExt.clone(),
            ..Default::default()
        };
        self.writeBytes(&mut entries, key.clone(), &b)?;
        Ok(key)
    }

    // GetRaw - gets an item from the store.
    fn GetRaw(&self, key: &Key) -> Result<Vec<u8>> {
        let guard = self.entries.read();

        let res: Result<Vec<u8>> = (|| {
            let raw = std::fs::read(PathBuf::from(&self.directory).join(key.String()))?;

            if raw.len() == 0 {
                return Err(anyhow!(std::io::Error::from(std::io::ErrorKind::NotFound)));
            }

            if key.Compress {
                return s2::Decode(&raw);
            }

            Ok(raw)
        })();

        // defer: RUnlock, then on error remove the entry
        drop(guard);
        if let Err(err) = &res {
            if !isNotExist(err) {
                // Upon error we remove the entry.
                let _ = self.Del(key);
            }
        }
        res
    }

    // Get - gets an item from the store.
    fn Get(&self, key: &Key) -> Result<I> {
        // a file without any value (e.g. only blanks) is an error, Go would index out of range here
        self.GetMultiple(key)?.into_iter().next().ok_or_else(|| anyhow!("no item in store entry {}", key.String()))
    }

    // GetMultiple will read the multi payload file and fetch the items
    fn GetMultiple(&self, key: &Key) -> Result<Vec<I>> {
        let raw = self.GetRaw(key)?;

        let mut items: Vec<I> = Vec::new();
        let decoder = serde_json::Deserializer::from_slice(&raw).into_iter::<I>();
        for item in decoder {
            let item = item?;
            items.push(item);
        }

        Ok(items)
    }

    // Del - Deletes an entry from the store.
    fn Del(&self, key: &Key) -> Result<()> {
        let mut entries = self.entries.write();
        self.del(&mut entries, key.clone())
    }

    // Len returns the entry count.
    fn Len(&self) -> i32 {
        let entries = self.entries.read();
        let l = entries.len();
        l as i32
    }

    // List - lists all files registered in the store.
    fn List(&self) -> Vec<Key> {
        let entriesMap = self.entries.read();

        let mut entries: Vec<String> = Vec::with_capacity(entriesMap.len());
        for entry in entriesMap.keys() {
            entries.push(entry.clone());
        }

        // Sort entries...
        entries.sort_by(|a, b| entriesMap[a].cmp(&entriesMap[b]));

        let mut keys: Vec<Key> = Vec::new();
        for i in 0..entries.len() {
            keys.push(parseKey(&entries[i]));
        }

        keys
    }
}
