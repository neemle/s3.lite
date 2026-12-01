//! In-memory metadata documents and storage reports for service-core unit tests.
use crate::admin_types;
use anyhow::{Error, Result};
use async_trait::async_trait;
use parking_lot::{Mutex, RwLock};
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::{dynamic_timeouts::DynamicTimeout, miscutil::ItemOrErr, sysdirs::SysDirs};
use s3lite_ports::cmd::{
    BucketOptions, DeleteBucketOptions, MakeBucketOptions, ObjectOptions, RestoreRequestStatus, WalkOptions,
};
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ports::ports::object::{
    BucketPrefix, CopyPartSpec, CopySpec, ListObjectsArgs, ListObjectsV2Args, ListUploadsArgs, ListVersionsArgs,
    ObjectLayer, ObjectRef, PartRef, PartsPage, ReadRequest, UploadRef,
};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_s3client::pkg::tags;
use s3lite_types::cmd::{
    BucketInfo, BucketNotFound, CompletePart, DataUsageInfo, FileInfo, ListMultipartsInfo, ListObjectVersionsInfo,
    ListObjectsInfo, ListObjectsV2Info, ListPartsInfo, MultipartInfo, NewMultipartUploadResult, ObjectInfo,
    ObjectNotFound, PartInfo, StorageError, StorageInfo,
};
use s3lite_types::reloc::erasure::{CopyObjectPlan, HealObjectFn, HealthOptions, HealthResult, ObjectLockRequest};
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete};
use std::collections::HashMap;
use std::io::Cursor;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::io::AsyncReadExt;

pub(crate) struct MemoryObjects {
    pub(crate) sys_dirs: SysDirs,
    pub(crate) bucket: String,
    pub(crate) bucket_exists: bool,
    pub(crate) lock_available: bool,
    pub(crate) lock_paths: Mutex<Vec<String>>,
    pub(crate) unlocked: Arc<AtomicUsize>,
    pub(crate) storage: StorageInfo,
    pub(crate) failures_on_read: RwLock<HashMap<String, StorageError>>,
    pub(crate) failure_on_write: Mutex<Option<StorageError>>,
    documents: RwLock<HashMap<String, Vec<u8>>>,
}

impl MemoryObjects {
    pub(crate) fn new(bucket: &str) -> Self {
        Self {
            sys_dirs: SysDirs::standard(),
            bucket: bucket.into(),
            bucket_exists: true,
            lock_available: true,
            lock_paths: Mutex::new(Vec::new()),
            unlocked: Arc::new(AtomicUsize::new(0)),
            storage: StorageInfo::default(),
            failures_on_read: RwLock::new(HashMap::new()),
            failure_on_write: Mutex::new(None),
            documents: RwLock::new(HashMap::new()),
        }
    }

    pub(crate) fn set_document(&self, name: &str, bytes: Vec<u8>) {
        self.documents.write().insert(name.into(), bytes);
    }

    pub(crate) fn document(&self, name: &str) -> Option<Vec<u8>> {
        self.documents.read().get(name).cloned()
    }

    fn read(&self, bucket: &str, object: &str) -> Result<Vec<u8>> {
        assert_eq!(bucket, self.sys_dirs.meta());
        if let Some(error) = self.failures_on_read.read().get(object).copied() {
            return Err(error.into());
        }
        self.document(object).ok_or_else(|| {
            ObjectNotFound {
                bucket: bucket.into(),
                object: object.into(),
                ..Default::default()
            }
            .into()
        })
    }
}

struct MetadataLock {
    available: bool,
    unlocked: Arc<AtomicUsize>,
}

#[async_trait]
impl RWLocker for MetadataLock {
    async fn get_lock(&self, ctx: &Ctx, _: &DynamicTimeout) -> Result<LockContext> {
        anyhow::ensure!(self.available, "the metadata lock is held by another request");
        Ok(LockContext {
            ctx: ctx.child(),
            cancel: None,
        })
    }

    fn unlock_exclusive(&self, _lock: LockContext) {
        self.unlocked.fetch_add(1, Ordering::SeqCst);
    }

    async fn get_r_lock(&self, _: &Ctx, _: &DynamicTimeout) -> Result<LockContext> {
        unreachable!("metadata writes need an exclusive lock")
    }

    fn r_unlock(&self, _lock: LockContext) {
        unreachable!("metadata writes need an exclusive lock")
    }
}

#[async_trait]
impl ObjectLayer for MemoryObjects {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn sys_dirs(&self) -> &s3lite_kernel::domain::kernel::sysdirs::SysDirs {
        &self.sys_dirs
    }

    fn new_ns_lock(&self, bucket: &str, objects: &[&str]) -> Arc<dyn RWLocker> {
        assert_eq!(bucket, self.sys_dirs.meta());
        self.lock_paths
            .lock()
            .extend(objects.iter().map(|path| (*path).to_owned()));
        Arc::new(MetadataLock {
            available: self.lock_available,
            unlocked: self.unlocked.clone(),
        })
    }

    fn new_object_ns_lock(&self, _bucket: &str, _object: &str) -> Arc<dyn RWLocker> {
        unreachable!("this object fixture does not implement new_object_ns_lock")
    }

    async fn lock_objects(
        &self,
        _ctx: &Ctx,
        _reqs: &[ObjectLockRequest],
    ) -> Result<(LockContext, Box<dyn FnOnce() + Send>)> {
        unreachable!("this object fixture does not implement lock_objects")
    }

    async fn prepare_copy_object(&self, _ctx: &Ctx, _spec: CopySpec<'_>) -> Result<CopyObjectPlan> {
        unreachable!("this object fixture does not implement prepare_copy_object")
    }

    async fn shutdown(&self, _ctx: &Ctx) -> Result<()> {
        unreachable!("this object fixture does not implement shutdown")
    }

    async fn ns_scanner(
        &self,
        _ctx: &Ctx,
        _updates: tokio::sync::mpsc::Sender<DataUsageInfo>,
        _want_cycle: u32,
        _scan_mode: admin_types::HealScanMode,
    ) -> Result<()> {
        unreachable!("this object fixture does not implement ns_scanner")
    }

    fn backend_info(&self) -> admin_types::BackendInfo {
        self.storage.backend.clone()
    }

    fn legacy(&self) -> bool {
        unreachable!("this object fixture does not implement legacy")
    }

    async fn storage_info(&self, _ctx: &Ctx, _metrics: bool) -> StorageInfo {
        self.storage.clone()
    }

    async fn local_storage_info(&self, _ctx: &Ctx, _metrics: bool) -> StorageInfo {
        self.storage.clone()
    }

    async fn make_bucket(&self, _ctx: &Ctx, _bucket: &str, _options: MakeBucketOptions) -> Result<()> {
        unreachable!("this object fixture does not implement make_bucket")
    }

    async fn get_bucket_info(&self, _ctx: &Ctx, bucket: &str, options: BucketOptions) -> Result<BucketInfo> {
        assert_eq!(bucket, self.bucket);
        assert!(options.no_metadata);
        if self.bucket_exists {
            Ok(BucketInfo {
                name: bucket.into(),
                ..Default::default()
            })
        } else {
            Err(BucketNotFound {
                bucket: bucket.into(),
                ..Default::default()
            }
            .into())
        }
    }

    async fn list_buckets(&self, _ctx: &Ctx, _options: BucketOptions) -> Result<Vec<BucketInfo>> {
        unreachable!("this object fixture does not implement list_buckets")
    }

    async fn delete_bucket(&self, _ctx: &Ctx, _bucket: &str, _options: DeleteBucketOptions) -> Result<()> {
        unreachable!("this object fixture does not implement delete_bucket")
    }

    async fn list_objects(&self, _ctx: &Ctx, _args: ListObjectsArgs<'_>) -> Result<ListObjectsInfo> {
        unreachable!("this object fixture does not implement list_objects")
    }

    async fn list_objects_v2(&self, _ctx: &Ctx, _args: ListObjectsV2Args<'_>) -> Result<ListObjectsV2Info> {
        unreachable!("this object fixture does not implement list_objects_v2")
    }

    async fn list_object_versions(&self, _ctx: &Ctx, _args: ListVersionsArgs<'_>) -> Result<ListObjectVersionsInfo> {
        unreachable!("this object fixture does not implement list_object_versions")
    }

    async fn walk(
        &self,
        _ctx: &Ctx,
        _scope: BucketPrefix<'_>,
        _results: tokio::sync::mpsc::Sender<ItemOrErr<ObjectInfo>>,
        _options: WalkOptions,
    ) -> Result<()> {
        unreachable!("this object fixture does not implement walk")
    }

    async fn get_object_n_info(
        &self,
        _ctx: &Ctx,
        object: ObjectRef<'_>,
        _request: ReadRequest,
        _options: ObjectOptions,
    ) -> Result<GetObjectReader> {
        let bytes = self.read(object.bucket, object.object)?;
        Ok(GetObjectReader {
            obj_info: ObjectInfo {
                bucket: object.bucket.into(),
                name: object.object.into(),
                size: bytes.len() as i64,
                mod_time: s3lite_time::Timestamp::now(),
                ..Default::default()
            },
            reader: Box::new(Cursor::new(bytes)),
            clean_up_fns: Vec::new(),
            once: std::sync::Once::new(),
        })
    }

    async fn get_object_info(
        &self,
        _ctx: &Ctx,
        bucket: &str,
        object: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        let bytes = self.read(bucket, object)?;
        Ok(ObjectInfo {
            bucket: bucket.into(),
            name: object.into(),
            size: bytes.len() as i64,
            ..Default::default()
        })
    }

    async fn put_object(
        &self,
        _ctx: &Ctx,
        object: ObjectRef<'_>,
        data: PutObjReader,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        assert_eq!(object.bucket, self.sys_dirs.meta());
        if let Some(error) = *self.failure_on_write.lock() {
            return Err(error.into());
        }
        let hash_reader = data.reader.expect("a document write carries a reader");
        let mut reader = s3lite_hash::internal::hash::ArcReaderIo(hash_reader);
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        let size = bytes.len() as i64;
        self.set_document(object.object, bytes);
        Ok(ObjectInfo {
            bucket: object.bucket.into(),
            name: object.object.into(),
            size,
            ..Default::default()
        })
    }

    async fn copy_object(&self, _ctx: &Ctx, _spec: CopySpec<'_>) -> Result<ObjectInfo> {
        unreachable!("this object fixture does not implement copy_object")
    }

    async fn delete_object(
        &self,
        _ctx: &Ctx,
        bucket: &str,
        object: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        assert_eq!(bucket, self.sys_dirs.meta());
        self.documents.write().remove(object);
        Ok(ObjectInfo {
            bucket: bucket.into(),
            name: object.into(),
            ..Default::default()
        })
    }

    async fn delete_objects(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _objects: Vec<ObjectToDelete>,
        _options: ObjectOptions,
    ) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        unreachable!("this object fixture does not implement delete_objects")
    }

    async fn transition_object(&self, _ctx: &Ctx, _bucket: &str, _object: &str, _options: ObjectOptions) -> Result<()> {
        unreachable!("this object fixture does not implement transition_object")
    }

    async fn restore_transitioned_object(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<()> {
        unreachable!("this object fixture does not implement restore_transitioned_object")
    }

    async fn restore_request(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _options: ObjectOptions,
        _target: ObjectInfo,
    ) -> Result<RestoreRequestStatus> {
        unreachable!("this object fixture does not implement restore_request")
    }

    async fn list_multipart_uploads(&self, _ctx: &Ctx, _args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo> {
        unreachable!("this object fixture does not implement list_multipart_uploads")
    }

    async fn new_multipart_upload(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<NewMultipartUploadResult> {
        unreachable!("this object fixture does not implement new_multipart_upload")
    }

    async fn copy_object_part(&self, _ctx: &Ctx, _spec: CopyPartSpec<'_>) -> Result<PartInfo> {
        unreachable!("this object fixture does not implement copy_object_part")
    }

    async fn put_object_part(
        &self,
        _ctx: &Ctx,
        _part: PartRef<'_>,
        _data: PutObjReader,
        _options: ObjectOptions,
    ) -> Result<PartInfo> {
        unreachable!("this object fixture does not implement put_object_part")
    }

    async fn get_multipart_info(
        &self,
        _ctx: &Ctx,
        _upload: UploadRef<'_>,
        _options: ObjectOptions,
    ) -> Result<MultipartInfo> {
        unreachable!("this object fixture does not implement get_multipart_info")
    }

    async fn list_object_parts(
        &self,
        _ctx: &Ctx,
        _upload: UploadRef<'_>,
        _page: PartsPage,
        _options: ObjectOptions,
    ) -> Result<ListPartsInfo> {
        unreachable!("this object fixture does not implement list_object_parts")
    }

    async fn abort_multipart_upload(&self, _ctx: &Ctx, _upload: UploadRef<'_>, _options: ObjectOptions) -> Result<()> {
        unreachable!("this object fixture does not implement abort_multipart_upload")
    }

    async fn complete_multipart_upload(
        &self,
        _ctx: &Ctx,
        _upload: UploadRef<'_>,
        _uploaded_parts: Vec<CompletePart>,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        unreachable!("this object fixture does not implement complete_multipart_upload")
    }

    fn get_disks(&self, _pool_idx: i32, _set_idx: i32) -> Result<Vec<Arc<dyn StorageAPI>>> {
        unreachable!("this object fixture does not implement get_disks")
    }

    fn set_drive_counts(&self) -> Vec<i32> {
        unreachable!("this object fixture does not implement set_drive_counts")
    }

    async fn heal_format(&self, _ctx: &Ctx, _dry_run: bool) -> Result<admin_types::HealResultItem> {
        unreachable!("this object fixture does not implement heal_format")
    }

    async fn heal_bucket(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _options: admin_types::HealOpts,
    ) -> Result<admin_types::HealResultItem> {
        unreachable!("this object fixture does not implement heal_bucket")
    }

    async fn heal_object(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _version_id: &str,
        _options: admin_types::HealOpts,
    ) -> (admin_types::HealResultItem, Option<Error>) {
        unreachable!("this object fixture does not implement heal_object")
    }

    async fn heal_objects(
        &self,
        _ctx: &Ctx,
        _scope: BucketPrefix<'_>,
        _options: admin_types::HealOpts,
        _f: HealObjectFn,
    ) -> Result<()> {
        unreachable!("this object fixture does not implement heal_objects")
    }

    async fn check_abandoned_parts(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: admin_types::HealOpts,
    ) -> Result<()> {
        unreachable!("this object fixture does not implement check_abandoned_parts")
    }

    async fn health(&self, _ctx: &Ctx, _options: HealthOptions) -> HealthResult {
        unreachable!("this object fixture does not implement health")
    }

    async fn put_object_metadata(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        unreachable!("this object fixture does not implement put_object_metadata")
    }

    async fn decom_tiered_object(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _file_info: FileInfo,
        _options: ObjectOptions,
    ) -> Result<()> {
        unreachable!("this object fixture does not implement decom_tiered_object")
    }

    async fn put_object_tags(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _tags: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        unreachable!("this object fixture does not implement put_object_tags")
    }

    async fn get_object_tags(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<Option<tags::Tags>> {
        unreachable!("this object fixture does not implement get_object_tags")
    }

    async fn delete_object_tags(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        unreachable!("this object fixture does not implement delete_object_tags")
    }
}
