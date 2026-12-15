use anyhow::{Result};
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::{dynamic_timeouts::DynamicTimeout, miscutil::ItemOrErr, sysdirs::SysDirs};
use s3lite_ports::ports::locking::RWLocker;
use s3lite_types::cmd::{ObjectInfo, ObjectNotFound, StorageError};
use s3lite_types::reloc::locking::LockContext;
use s3lite_time::Timestamp;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

mod layer;
mod shared;
type ObjectRecords = BTreeMap<String, (ObjectInfo, Vec<u8>)>;

pub(crate) struct MemoryObjects {
    sys_dirs: SysDirs,
    records: Mutex<ObjectRecords>,
    locks: Mutex<HashMap<String, Arc<LocalLock>>>,
    read_failure: Mutex<Option<(String, StorageError, usize)>>,
    delete_failure: Mutex<Option<(String, StorageError)>>,
    write_failure: Mutex<Option<(String, StorageError)>>,
    walk_failure: Mutex<Option<StorageError>>,
    next_walk_item: Mutex<Option<ItemOrErr<ObjectInfo>>>,
}

impl Default for MemoryObjects {
    fn default() -> Self {
        Self {
            sys_dirs: SysDirs::standard(),
            records: Mutex::default(),
            locks: Mutex::default(),
            read_failure: Mutex::default(),
            delete_failure: Mutex::default(),
            write_failure: Mutex::default(),
            walk_failure: Mutex::default(),
            next_walk_item: Mutex::default(),
        }
    }
}

impl MemoryObjects {
    /// A layer over a volume whose system directory is not the default one.
    pub(crate) fn with_sys_dirs(sys_dirs: SysDirs) -> Self {
        Self { sys_dirs, ..Default::default() }
    }

    pub(crate) fn insert(&self, name: &str, bytes: Vec<u8>, modified: Timestamp) -> ObjectInfo {
        let info = ObjectInfo {
            bucket: self.sys_dirs.meta().to_owned(),
            name: name.to_owned(),
            mod_time: modified,
            size: bytes.len() as i64,
            ..Default::default()
        };
        self.records.lock().unwrap().insert(name.to_owned(), (info.clone(), bytes));
        info
    }

    pub(crate) fn record(&self, name: &str) -> Option<Vec<u8>> {
        self.records.lock().unwrap().get(name).map(|(_, bytes)| bytes.clone())
    }

    pub(crate) fn fail_next_read(&self, name: &str, error: StorageError) {
        *self.read_failure.lock().unwrap() = Some((name.to_owned(), error, 0));
    }

    /// Fails the read of `name` only after `skips` earlier reads of it have succeeded: the
    /// revision protocol reads a path twice, and a test often needs the second read to fail.
    pub(crate) fn fail_read_after(&self, name: &str, error: StorageError, skips: usize) {
        *self.read_failure.lock().unwrap() = Some((name.to_owned(), error, skips));
    }

    pub(crate) fn fail_next_delete(&self, name: &str, error: StorageError) {
        *self.delete_failure.lock().unwrap() = Some((name.to_owned(), error));
    }

    pub(crate) fn fail_next_write(&self, name: &str, error: StorageError) {
        *self.write_failure.lock().unwrap() = Some((name.to_owned(), error));
    }

    pub(super) fn fail_next_walk(&self, error: StorageError) {
        *self.walk_failure.lock().unwrap() = Some(error);
    }

    pub(crate) fn fail_next_walk_item(&self, error: StorageError) {
        self.queue_walk_item(ItemOrErr { item: ObjectInfo::default(), err: Some(error.into()) });
    }

    pub(crate) fn queue_walk_item(&self, item: ItemOrErr<ObjectInfo>) {
        *self.next_walk_item.lock().unwrap() = Some(item);
    }

    fn document(&self, bucket: &str, name: &str) -> Result<(ObjectInfo, Vec<u8>)> {
        assert_eq!(bucket, self.sys_dirs.meta());
        self.records.lock().unwrap().get(name).cloned().ok_or_else(|| {
            ObjectNotFound { bucket: bucket.into(), object: name.into(), ..Default::default() }.into()
        })
    }
}

#[derive(Default)]
struct LocalLock(Arc<tokio::sync::Mutex<()>>);
#[async_trait]
impl RWLocker for LocalLock {
    async fn get_lock(&self, ctx: &Ctx, _: &DynamicTimeout) -> Result<LockContext> {
        let lock = tokio::select! {
            lock = self.0.clone().lock_owned() => lock,
            _ = ctx.cancelled() => return Err(ctx.err().unwrap_or(s3lite_ctx::CtxError::Canceled).into()),
        };
        let held = Mutex::new(Some(lock));
        let cancel = Arc::new(move || drop(held.lock().unwrap().take()));
        Ok(LockContext { ctx: ctx.clone(), cancel: Some(cancel) })
    }

    fn unlock_exclusive(&self, acquired: LockContext) {
        acquired.cancel();
    }

    async fn get_r_lock(&self, ctx: &Ctx, timeout: &DynamicTimeout) -> Result<LockContext> {
        self.get_lock(ctx, timeout).await
    }

    fn r_unlock(&self, acquired: LockContext) {
        acquired.cancel();
    }
}

/// An operation that the IAM store does not perform on its object layer.
fn unused() -> ! {
    unreachable!("unexpected object-layer operation")
}
