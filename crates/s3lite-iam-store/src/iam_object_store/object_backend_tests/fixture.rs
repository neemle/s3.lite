use anyhow::{Error, Result};
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::{dynamic_timeouts::DynamicTimeout, miscutil::ItemOrErr, sysdirs::SysDirs};
use s3lite_ports::cmd::{BucketOptions, DeleteBucketOptions, MakeBucketOptions, ObjectOptions, WalkOptions};
use s3lite_ports::cmd::engine_vocab::RestoreRequestStatus;
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ports::ports::object::{
    BucketPrefix, CopyPartSpec, CopySpec, ListObjectsArgs, ListObjectsV2Args, ListUploadsArgs,
    ListVersionsArgs, ObjectLayer, ObjectRef, PartRef, PartsPage, ReadRequest, UploadRef,
};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::{
    BucketInfo, CompletePart, DataUsageInfo, FileInfo, ListMultipartsInfo, ListObjectVersionsInfo,
    ListObjectsInfo, ListObjectsV2Info, ListPartsInfo, MultipartInfo, NewMultipartUploadResult, ObjectInfo,
    ObjectNotFound, PartInfo, StorageError, StorageInfo,
};
use s3lite_types::reloc::erasure::{CopyObjectPlan, HealObjectFn, HealthOptions, HealthResult, ObjectLockRequest};
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete};
use s3lite_time::Timestamp;
use std::collections::{BTreeMap, HashMap};
use std::io::{Cursor, Read};
use std::sync::{Arc, Mutex, Once};
use crate::{admin_types, s3_client::pkg::tags};

mod shared;
mod default_vendor;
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

#[async_trait]
impl ObjectLayer for MemoryObjects {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn sys_dirs(&self) -> &SysDirs {
        &self.sys_dirs
    }

    fn new_ns_lock(&self, bucket: &str, objects: &[&str]) -> Arc<dyn RWLocker> {
        assert_eq!(bucket, self.sys_dirs.meta());
        self.locks.lock().unwrap().entry(objects.join("/")).or_default().clone()
    }

    fn new_object_ns_lock(&self, bucket: &str, object: &str) -> Arc<dyn RWLocker> {
        self.new_ns_lock(bucket, &[object])
    }

    fn legacy(&self) -> bool {
        false
    }

    async fn walk(
        &self,
        ctx: &Ctx,
        scope: BucketPrefix<'_>,
        results: tokio::sync::mpsc::Sender<ItemOrErr<ObjectInfo>>,
        _: WalkOptions,
    ) -> Result<()> {
        assert_eq!(scope.bucket, self.sys_dirs.meta());
        if let Some(error) = self.walk_failure.lock().unwrap().take() {
            return Err(error.into());
        }
        if let Some(item) = self.next_walk_item.lock().unwrap().take() {
            assert!(results.try_send(item).is_ok(), "walk must accept its first item");
            return Ok(());
        }
        let entries: Vec<_> = self.records.lock().unwrap().values()
            .filter(|(info, _)| info.name.starts_with(scope.prefix))
            .map(|(info, _)| info.clone())
            .collect();
        let ctx = ctx.clone();
        tokio::spawn(async move {
            for info in entries {
                let delivered = tokio::select! {
                    sent = results.send(ItemOrErr { item: info, err: None }) => sent.is_ok(),
                    _ = ctx.cancelled() => false,
                };
                if !delivered {
                    break;
                }
            }
        });
        Ok(())
    }

    async fn get_object_n_info(
        &self,
        ctx: &Ctx,
        object: ObjectRef<'_>,
        _: ReadRequest,
        _: ObjectOptions,
    ) -> Result<GetObjectReader> {
        if let Some(error) = ctx.err() {
            return Err(error.into());
        }
        {
            let mut failure = self.read_failure.lock().unwrap();
            if failure.as_ref().is_some_and(|(name, _, _)| name == object.object) {
                let (name, error, skips) = failure.take().unwrap();
                if skips == 0 {
                    return Err(error.into());
                }
                *failure = Some((name, error, skips - 1));
            }
        }
        let (obj_info, data) = self.document(object.bucket, object.object)?;
        Ok(GetObjectReader {
            reader: Box::new(Cursor::new(data)),
            obj_info,
            clean_up_fns: Vec::new(),
            once: Once::new(),
        })
    }

    async fn get_object_info(&self, _: &Ctx, bucket: &str, object: &str, _: ObjectOptions) -> Result<ObjectInfo> {
        self.document(bucket, object).map(|(info, _)| info)
    }

    async fn put_object(
        &self, ctx: &Ctx, object: ObjectRef<'_>, data: PutObjReader, options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        assert_eq!(object.bucket, self.sys_dirs.meta());
        assert!(options.max_parity);
        if let Some(error) = ctx.err() {
            return Err(error.into());
        }
        {
            let mut failure = self.write_failure.lock().unwrap();
            if failure.as_ref().is_some_and(|(name, _)| name == object.object) {
                return Err(failure.take().unwrap().1.into());
            }
        }
        let mut bytes = Vec::new();
        let mut reader = data.reader.as_ref().unwrap().as_ref();
        reader.read_to_end(&mut bytes)?;
        Ok(self.insert(object.object, bytes, Timestamp::now()))
    }

    async fn delete_object(&self, _: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        assert_eq!(bucket, self.sys_dirs.meta());
        assert!(options.delete_prefix && options.delete_prefix_object);
        let mut failure = self.delete_failure.lock().unwrap();
        if failure.as_ref().is_some_and(|(name, _)| name == object) {
            return Err(failure.take().unwrap().1.into());
        }
        Ok(self.records.lock().unwrap().remove(object).map(|(info, _)| info).unwrap_or_default())
    }

    async fn lock_objects(
        &self,
        _ctx: &Ctx,
        _reqs: &[ObjectLockRequest],
    ) -> Result<(LockContext, Box<dyn FnOnce() + Send>)> {
        panic!("unexpected object layer call: lock_objects");
    }

    async fn prepare_copy_object(&self, _ctx: &Ctx, _spec: CopySpec<'_>) -> Result<CopyObjectPlan> {
        panic!("unexpected object layer call: prepare_copy_object");
    }

    async fn shutdown(&self, _ctx: &Ctx) -> Result<()> {
        panic!("unexpected object layer call: shutdown");
    }

    async fn ns_scanner(
        &self,
        _ctx: &Ctx,
        _updates: tokio::sync::mpsc::Sender<DataUsageInfo>,
        _want_cycle: u32,
        _scan_mode: admin_types::HealScanMode,
    ) -> Result<()> {
        panic!("unexpected object layer call: ns_scanner");
    }

    fn backend_info(&self) -> admin_types::BackendInfo {
        panic!("unexpected object layer call: backend_info");
    }

    async fn storage_info(&self, _ctx: &Ctx, _metrics: bool) -> StorageInfo {
        panic!("unexpected object layer call: storage_info");
    }

    async fn local_storage_info(&self, _ctx: &Ctx, _metrics: bool) -> StorageInfo {
        panic!("unexpected object layer call: local_storage_info");
    }

    async fn make_bucket(&self, _ctx: &Ctx, _bucket: &str, _options: MakeBucketOptions) -> Result<()> {
        panic!("unexpected object layer call: make_bucket");
    }

    async fn get_bucket_info(&self, _ctx: &Ctx, _bucket: &str, _options: BucketOptions) -> Result<BucketInfo> {
        panic!("unexpected object layer call: get_bucket_info");
    }

    async fn list_buckets(&self, _ctx: &Ctx, _options: BucketOptions) -> Result<Vec<BucketInfo>> {
        panic!("unexpected object layer call: list_buckets");
    }

    async fn delete_bucket(&self, _ctx: &Ctx, _bucket: &str, _options: DeleteBucketOptions) -> Result<()> {
        panic!("unexpected object layer call: delete_bucket");
    }

    async fn list_objects(&self, _ctx: &Ctx, _args: ListObjectsArgs<'_>) -> Result<ListObjectsInfo> {
        panic!("unexpected object layer call: list_objects");
    }

    async fn list_objects_v2(&self, _ctx: &Ctx, _args: ListObjectsV2Args<'_>) -> Result<ListObjectsV2Info> {
        panic!("unexpected object layer call: list_objects_v2");
    }

    async fn list_object_versions(&self, _ctx: &Ctx, _args: ListVersionsArgs<'_>) -> Result<ListObjectVersionsInfo> {
        panic!("unexpected object layer call: list_object_versions");
    }

    async fn copy_object(&self, _ctx: &Ctx, _spec: CopySpec<'_>) -> Result<ObjectInfo> {
        panic!("unexpected object layer call: copy_object");
    }

    async fn delete_objects(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _objects: Vec<ObjectToDelete>,
        _options: ObjectOptions,
    ) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        panic!("unexpected object layer call: delete_objects");
    }

    async fn transition_object(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<()> {
        panic!("unexpected object layer call: transition_object");
    }

    async fn restore_transitioned_object(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<()> {
        panic!("unexpected object layer call: restore_transitioned_object");
    }

    async fn restore_request(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _options: ObjectOptions,
        _target: ObjectInfo,
    ) -> Result<RestoreRequestStatus> {
        panic!("unexpected object layer call: restore_request");
    }

    async fn list_multipart_uploads(&self, _ctx: &Ctx, _args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo> {
        panic!("unexpected object layer call: list_multipart_uploads");
    }

    async fn new_multipart_upload(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<NewMultipartUploadResult> {
        panic!("unexpected object layer call: new_multipart_upload");
    }

    async fn copy_object_part(&self, _ctx: &Ctx, _spec: CopyPartSpec<'_>) -> Result<PartInfo> {
        panic!("unexpected object layer call: copy_object_part");
    }

    async fn put_object_part(
        &self,
        _ctx: &Ctx,
        _part: PartRef<'_>,
        _data: PutObjReader,
        _options: ObjectOptions,
    ) -> Result<PartInfo> {
        panic!("unexpected object layer call: put_object_part");
    }

    async fn get_multipart_info(
        &self,
        _ctx: &Ctx,
        _upload: UploadRef<'_>,
        _options: ObjectOptions,
    ) -> Result<MultipartInfo> {
        panic!("unexpected object layer call: get_multipart_info");
    }

    async fn list_object_parts(
        &self,
        _ctx: &Ctx,
        _upload: UploadRef<'_>,
        _page: PartsPage,
        _options: ObjectOptions,
    ) -> Result<ListPartsInfo> {
        panic!("unexpected object layer call: list_object_parts");
    }

    async fn abort_multipart_upload(
        &self,
        _ctx: &Ctx,
        _upload: UploadRef<'_>,
        _options: ObjectOptions,
    ) -> Result<()> {
        panic!("unexpected object layer call: abort_multipart_upload");
    }

    async fn complete_multipart_upload(
        &self,
        _ctx: &Ctx,
        _upload: UploadRef<'_>,
        _uploaded_parts: Vec<CompletePart>,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected object layer call: complete_multipart_upload");
    }

    fn get_disks(&self, _pool_idx: i32, _set_idx: i32) -> Result<Vec<Arc<dyn StorageAPI>>> {
        panic!("unexpected object layer call: get_disks");
    }

    fn set_drive_counts(&self) -> Vec<i32> {
        panic!("unexpected object layer call: set_drive_counts");
    }

    async fn heal_format(&self, _ctx: &Ctx, _dry_run: bool) -> Result<admin_types::HealResultItem> {
        panic!("unexpected object layer call: heal_format");
    }

    async fn heal_bucket(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _options: admin_types::HealOpts,
    ) -> Result<admin_types::HealResultItem> {
        panic!("unexpected object layer call: heal_bucket");
    }

    async fn heal_object(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _version_id: &str,
        _options: admin_types::HealOpts,
    ) -> (admin_types::HealResultItem, Option<Error>) {
        panic!("unexpected object layer call: heal_object");
    }

    async fn heal_objects(
        &self,
        _ctx: &Ctx,
        _scope: BucketPrefix<'_>,
        _options: admin_types::HealOpts,
        _f: HealObjectFn,
    ) -> Result<()> {
        panic!("unexpected object layer call: heal_objects");
    }

    async fn check_abandoned_parts(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: admin_types::HealOpts,
    ) -> Result<()> {
        panic!("unexpected object layer call: check_abandoned_parts");
    }

    async fn health(&self, _ctx: &Ctx, _options: HealthOptions) -> HealthResult {
        panic!("unexpected object layer call: health");
    }

    async fn put_object_metadata(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected object layer call: put_object_metadata");
    }

    async fn decom_tiered_object(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _file_info: FileInfo,
        _options: ObjectOptions,
    ) -> Result<()> {
        panic!("unexpected object layer call: decom_tiered_object");
    }

    async fn put_object_tags(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _tags: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected object layer call: put_object_tags");
    }

    async fn get_object_tags(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<Option<tags::Tags>> {
        panic!("unexpected object layer call: get_object_tags");
    }

    async fn delete_object_tags(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected object layer call: delete_object_tags");
    }
}
