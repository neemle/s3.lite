use crate::admin_types;
use crate::internal::hash::ReaderPtr;
use crate::prelude::{Error, Result};
use crate::s3_client::pkg::tags;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::{miscutil::ItemOrErr, sysdirs::SysDirs};
use s3lite_ports::cmd::engine_vocab::RestoreRequestStatus;
use s3lite_ports::cmd::{BucketOptions, DeleteBucketOptions, MakeBucketOptions, ObjectOptions, WalkOptions};
use s3lite_ports::ports::{locking::RWLocker, object::*, storage::StorageAPI};
use s3lite_types::cmd::*;
use s3lite_types::reloc::{
    erasure::{CopyObjectPlan, HealObjectFn, HealthOptions, HealthResult, ObjectLockRequest},
    locking::LockContext,
    readers::{GetObjectReader, PutObjReader},
    usage::{DeletedObject, ObjectToDelete},
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use s3lite_time::Timestamp;
use tokio::io::AsyncReadExt;

pub(crate) struct ConfigObjects {
    sys: SysDirs,
    pub(crate) files: Mutex<HashMap<String, Vec<u8>>>,
    pub(super) fail_read: AtomicBool,
    /// The buckets of the layer, by name (a deleted bucket stays here with its deletion time, as the layer lists it).
    pub(crate) buckets: Mutex<BTreeMap<String, BucketInfo>>,
    /// The operations that fail with a faulty drive while their name is in the set.
    faults: Mutex<HashSet<&'static str>>,
    /// The calls of an operation that still succeed before its fault starts.
    grace: Mutex<HashMap<&'static str, usize>>,
    locks: Mutex<HashMap<String, Arc<LocalLock>>>,
}

/// The namespace lock of the layer: one mutex per name.
#[derive(Default)]
struct LocalLock(Arc<tokio::sync::Mutex<()>>, bool);

#[async_trait::async_trait]
impl RWLocker for LocalLock {
    async fn get_lock(&self, ctx: &Ctx, _: &s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout) -> Result<LockContext> {
        if self.1 {
            return Err(anyhow::anyhow!("the lock was not granted in time"));
        }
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
    async fn get_r_lock(&self, ctx: &Ctx, timeout: &s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout) -> Result<LockContext> {
        self.get_lock(ctx, timeout).await
    }
    fn r_unlock(&self, acquired: LockContext) {
        acquired.cancel();
    }
}

impl ConfigObjects {
    pub(crate) fn new() -> Self {
        Self {
            sys: SysDirs::new(".test-site-config.sys").unwrap(),
            files: Mutex::new(HashMap::new()),
            fail_read: AtomicBool::new(false),
            buckets: Mutex::new(BTreeMap::new()),
            faults: Mutex::new(HashSet::new()),
            grace: Mutex::new(HashMap::new()),
            locks: Mutex::new(HashMap::new()),
        }
    }

    /// Makes the named operation (`list_buckets`, `get_bucket_info`, `make_bucket`, `delete_bucket`, `walk`, `put`, `delete`, `lock`, `bucket_already_exists`) fail.
    pub(crate) fn fail(&self, operation: &'static str) {
        self.faults.lock().unwrap().insert(operation);
    }

    /// Every read of a file of the layer fails with a faulty drive while `failing` holds.
    pub(crate) fn fail_reads(&self, failing: bool) {
        self.fail_read.store(failing, Ordering::SeqCst);
    }

    /// The named operation fails from its call number `calls` + 1 on.
    pub(crate) fn fail_after(&self, operation: &'static str, calls: usize) {
        self.grace.lock().unwrap().insert(operation, calls);
        self.fail(operation);
    }

    pub(crate) fn heal(&self, operation: &'static str) {
        self.faults.lock().unwrap().remove(operation);
    }

    fn failing(&self, operation: &'static str) -> Result<()> {
        if self.faults.lock().unwrap().contains(operation) {
            if let Some(left) = self.grace.lock().unwrap().get_mut(operation).filter(|left| **left > 0) {
                *left -= 1;
                return Ok(());
            }
            return Err(StorageError::FaultyDisk.into());
        }
        Ok(())
    }

    /// The metadata file of a bucket on the drives, as the bucket metadata system writes it.
    pub(crate) fn put_bucket_file(&self, metadata: &crate::BucketMetadata) {
        let mut bytes = crate::BUCKET_METADATA_FORMAT.to_le_bytes().to_vec();
        bytes.extend(crate::BUCKET_METADATA_VERSION.to_le_bytes());
        let bytes = metadata.marshal_msg(bytes).unwrap();
        let path = format!("{}/{}/{}", crate::BUCKET_META_PREFIX, metadata.name, crate::BUCKET_METADATA_FILE);
        self.files.lock().unwrap().insert(path, bytes);
    }

    /// A live bucket created at `created`.
    pub(crate) fn add_bucket(&self, name: &str, created: Timestamp) {
        self.buckets.lock().unwrap().insert(name.into(), BucketInfo { name: name.into(), created, ..Default::default() });
    }

    /// A bucket that was deleted at `deleted` (the layer still lists it when asked for deleted buckets).
    pub(crate) fn add_deleted_bucket(&self, name: &str, created: Timestamp, deleted: Timestamp) {
        self.buckets.lock().unwrap().insert(name.into(), BucketInfo { name: name.into(), created, deleted, ..Default::default() });
    }
}

#[async_trait::async_trait]
#[allow(unused_variables)]
impl ObjectLayer for ConfigObjects {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn sys_dirs(&self) -> &s3lite_kernel::domain::kernel::sysdirs::SysDirs {
        &self.sys
    }

    fn new_ns_lock(&self, bucket: &str, objects: &[&str]) -> Arc<dyn RWLocker> {
        assert_eq!(bucket, self.sys.meta());
        if self.failing("lock").is_err() {
            return Arc::new(LocalLock(Arc::default(), true));
        }
        let lock: Arc<LocalLock> = self.locks.lock().unwrap().entry(objects.join("/")).or_default().clone();
        lock
    }

    fn new_object_ns_lock(&self, bucket: &str, object: &str) -> Arc<dyn RWLocker> {
        self.new_ns_lock(bucket, &[object])
    }

    async fn lock_objects(
        &self,
        ctx: &Ctx,
        reqs: &[ObjectLockRequest],
    ) -> Result<(LockContext, Box<dyn FnOnce() + Send>)> {
        panic!("unexpected object layer call: lock_objects");
    }

    async fn prepare_copy_object(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<CopyObjectPlan> {
        panic!("unexpected object layer call: prepare_copy_object");
    }

    async fn shutdown(&self, ctx: &Ctx) -> Result<()> {
        panic!("unexpected object layer call: shutdown");
    }

    async fn ns_scanner(
        &self,
        ctx: &Ctx,
        updates: tokio::sync::mpsc::Sender<DataUsageInfo>,
        want_cycle: u32,
        scan_mode: admin_types::HealScanMode,
    ) -> Result<()> {
        panic!("unexpected object layer call: ns_scanner");
    }

    fn backend_info(&self) -> admin_types::BackendInfo {
        panic!("unexpected object layer call: backend_info");
    }

    fn legacy(&self) -> bool {
        false
    }

    async fn storage_info(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        panic!("unexpected object layer call: storage_info");
    }

    async fn local_storage_info(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        panic!("unexpected object layer call: local_storage_info");
    }

    async fn make_bucket(&self, ctx: &Ctx, bucket: &str, options: MakeBucketOptions) -> Result<()> {
        self.failing("make_bucket")?;
        if self.faults.lock().unwrap().contains("bucket_already_exists") {
            return Err(BucketAlreadyExists { bucket: bucket.into(), ..Default::default() }.into());
        }
        let mut buckets = self.buckets.lock().unwrap();
        if buckets.get(bucket).is_some_and(|info| info.deleted.is_zero()) {
            return Err(BucketExists { bucket: bucket.into(), ..Default::default() }.into());
        }
        buckets.insert(bucket.into(), BucketInfo { name: bucket.into(), created: options.created_at, ..Default::default() });
        Ok(())
    }

    async fn get_bucket_info(&self, ctx: &Ctx, bucket: &str, options: BucketOptions) -> Result<BucketInfo> {
        self.failing("get_bucket_info")?;
        match self.buckets.lock().unwrap().get(bucket) {
            Some(info) if info.deleted.is_zero() || options.deleted => Ok(info.clone()),
            _ => Err(BucketNotFound { bucket: bucket.into(), ..Default::default() }.into()),
        }
    }

    async fn list_buckets(&self, ctx: &Ctx, options: BucketOptions) -> Result<Vec<BucketInfo>> {
        self.failing("list_buckets")?;
        Ok(self.buckets.lock().unwrap().values().filter(|info| info.deleted.is_zero() || options.deleted).cloned().collect())
    }

    async fn delete_bucket(&self, ctx: &Ctx, bucket: &str, options: DeleteBucketOptions) -> Result<()> {
        self.failing("delete_bucket")?;
        match self.buckets.lock().unwrap().remove(bucket) {
            Some(_) => Ok(()),
            None => Err(BucketNotFound { bucket: bucket.into(), ..Default::default() }.into()),
        }
    }

    async fn list_objects(&self, ctx: &Ctx, args: ListObjectsArgs<'_>) -> Result<ListObjectsInfo> {
        panic!("unexpected object layer call: list_objects");
    }

    async fn list_objects_v2(&self, ctx: &Ctx, args: ListObjectsV2Args<'_>) -> Result<ListObjectsV2Info> {
        panic!("unexpected object layer call: list_objects_v2");
    }

    async fn list_object_versions(&self, ctx: &Ctx, args: ListVersionsArgs<'_>) -> Result<ListObjectVersionsInfo> {
        panic!("unexpected object layer call: list_object_versions");
    }

    async fn walk(
        &self,
        ctx: &Ctx,
        scope: BucketPrefix<'_>,
        results: tokio::sync::mpsc::Sender<ItemOrErr<ObjectInfo>>,
        options: WalkOptions,
    ) -> Result<()> {
        assert_eq!(scope.bucket, self.sys.meta());
        self.failing("walk")?;
        let entries: Vec<ObjectInfo> = self.files.lock().unwrap().iter().filter(|(name, _)| name.starts_with(scope.prefix)).map(|(name, content)| ObjectInfo { bucket: scope.bucket.into(), name: name.clone(), size: content.len() as i64, mod_time: Timestamp::now(), ..Default::default() }).collect();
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
        request: ReadRequest,
        options: ObjectOptions,
    ) -> Result<GetObjectReader> {
        assert_eq!(object.bucket, self.sys.meta());
        self.failing("read")?;
        if self.fail_read.load(Ordering::SeqCst) {
            return Err(StorageError::FaultyDisk.into());
        }
        let content = self
            .files
            .lock()
            .unwrap()
            .get(object.object)
            .cloned()
            .ok_or_else(|| to_object_err(StorageError::FileNotFound.into(), &[object.bucket, object.object]))?;
        let info = ObjectInfo {
            name: object.object.into(),
            size: content.len() as i64,
            ..Default::default()
        };
        Ok(GetObjectReader {
            reader: Box::new(std::io::Cursor::new(content)),
            obj_info: info,
            clean_up_fns: Vec::new(),
            once: std::sync::Once::new(),
        })
    }

    async fn get_object_info(
        &self,
        ctx: &Ctx,
        bucket: &str,
        object: &str,
        options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected object layer call: get_object_info");
    }

    async fn put_object(
        &self,
        ctx: &Ctx,
        object: ObjectRef<'_>,
        data: PutObjReader,
        options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        assert_eq!(object.bucket, self.sys.meta());
        assert!(options.max_parity);
        self.failing("put")?;
        let mut bytes = Vec::new();
        data.reader.clone_reader().read_to_end(&mut bytes).await?;
        self.files.lock().unwrap().insert(object.object.into(), bytes);
        Ok(ObjectInfo {
            name: object.object.into(),
            ..Default::default()
        })
    }

    async fn copy_object(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<ObjectInfo> {
        panic!("unexpected object layer call: copy_object");
    }

    async fn delete_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        assert_eq!(bucket, self.sys.meta());
        assert!(options.delete_prefix && options.delete_prefix_object);
        self.failing("delete")?;
        self.files.lock().unwrap().remove(object);
        Ok(ObjectInfo {
            name: object.into(),
            ..Default::default()
        })
    }

    async fn delete_objects(
        &self,
        ctx: &Ctx,
        bucket: &str,
        objects: Vec<ObjectToDelete>,
        options: ObjectOptions,
    ) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        panic!("unexpected object layer call: delete_objects");
    }

    async fn transition_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<()> {
        panic!("unexpected object layer call: transition_object");
    }

    async fn restore_transitioned_object(
        &self,
        ctx: &Ctx,
        bucket: &str,
        object: &str,
        options: ObjectOptions,
    ) -> Result<()> {
        panic!("unexpected object layer call: restore_transitioned_object");
    }

    async fn restore_request(
        &self,
        ctx: &Ctx,
        object: ObjectRef<'_>,
        options: ObjectOptions,
        target: ObjectInfo,
    ) -> Result<RestoreRequestStatus> {
        panic!("unexpected object layer call: restore_request");
    }

    async fn list_multipart_uploads(&self, ctx: &Ctx, args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo> {
        panic!("unexpected object layer call: list_multipart_uploads");
    }

    async fn new_multipart_upload(
        &self,
        ctx: &Ctx,
        bucket: &str,
        object: &str,
        options: ObjectOptions,
    ) -> Result<NewMultipartUploadResult> {
        panic!("unexpected object layer call: new_multipart_upload");
    }

    async fn copy_object_part(&self, ctx: &Ctx, spec: CopyPartSpec<'_>) -> Result<PartInfo> {
        panic!("unexpected object layer call: copy_object_part");
    }

    async fn put_object_part(
        &self,
        ctx: &Ctx,
        part: PartRef<'_>,
        data: PutObjReader,
        options: ObjectOptions,
    ) -> Result<PartInfo> {
        panic!("unexpected object layer call: put_object_part");
    }

    async fn get_multipart_info(
        &self,
        ctx: &Ctx,
        upload: UploadRef<'_>,
        options: ObjectOptions,
    ) -> Result<MultipartInfo> {
        panic!("unexpected object layer call: get_multipart_info");
    }

    async fn list_object_parts(
        &self,
        ctx: &Ctx,
        upload: UploadRef<'_>,
        page: PartsPage,
        options: ObjectOptions,
    ) -> Result<ListPartsInfo> {
        panic!("unexpected object layer call: list_object_parts");
    }

    async fn abort_multipart_upload(&self, ctx: &Ctx, upload: UploadRef<'_>, options: ObjectOptions) -> Result<()> {
        panic!("unexpected object layer call: abort_multipart_upload");
    }

    async fn complete_multipart_upload(
        &self,
        ctx: &Ctx,
        upload: UploadRef<'_>,
        uploaded_parts: Vec<CompletePart>,
        options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected object layer call: complete_multipart_upload");
    }

    fn get_disks(&self, pool_idx: i32, set_idx: i32) -> Result<Vec<Arc<dyn StorageAPI>>> {
        panic!("unexpected object layer call: get_disks");
    }

    fn set_drive_counts(&self) -> Vec<i32> {
        panic!("unexpected object layer call: set_drive_counts");
    }

    async fn heal_format(&self, ctx: &Ctx, dry_run: bool) -> Result<admin_types::HealResultItem> {
        panic!("unexpected object layer call: heal_format");
    }

    async fn heal_bucket(
        &self,
        ctx: &Ctx,
        bucket: &str,
        options: admin_types::HealOpts,
    ) -> Result<admin_types::HealResultItem> {
        panic!("unexpected object layer call: heal_bucket");
    }

    async fn heal_object(
        &self,
        ctx: &Ctx,
        object: ObjectRef<'_>,
        version_id: &str,
        options: admin_types::HealOpts,
    ) -> (admin_types::HealResultItem, Option<Error>) {
        panic!("unexpected object layer call: heal_object");
    }

    async fn heal_objects(
        &self,
        ctx: &Ctx,
        scope: BucketPrefix<'_>,
        options: admin_types::HealOpts,
        f: HealObjectFn,
    ) -> Result<()> {
        panic!("unexpected object layer call: heal_objects");
    }

    async fn check_abandoned_parts(
        &self,
        ctx: &Ctx,
        bucket: &str,
        object: &str,
        options: admin_types::HealOpts,
    ) -> Result<()> {
        panic!("unexpected object layer call: check_abandoned_parts");
    }

    async fn health(&self, ctx: &Ctx, options: HealthOptions) -> HealthResult {
        panic!("unexpected object layer call: health");
    }

    async fn put_object_metadata(
        &self,
        ctx: &Ctx,
        bucket: &str,
        object: &str,
        options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected object layer call: put_object_metadata");
    }

    async fn decom_tiered_object(
        &self,
        ctx: &Ctx,
        object: ObjectRef<'_>,
        file_info: FileInfo,
        options: ObjectOptions,
    ) -> Result<()> {
        panic!("unexpected object layer call: decom_tiered_object");
    }

    async fn put_object_tags(
        &self,
        ctx: &Ctx,
        object: ObjectRef<'_>,
        tags: &str,
        options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected object layer call: put_object_tags");
    }

    async fn get_object_tags(
        &self,
        ctx: &Ctx,
        bucket: &str,
        object: &str,
        options: ObjectOptions,
    ) -> Result<Option<tags::Tags>> {
        panic!("unexpected object layer call: get_object_tags");
    }

    async fn delete_object_tags(
        &self,
        ctx: &Ctx,
        bucket: &str,
        object: &str,
        options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected object layer call: delete_object_tags");
    }
}
