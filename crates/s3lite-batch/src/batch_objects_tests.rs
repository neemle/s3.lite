use s3lite_ports::cmd::engine_vocab::RestoreRequestStatus;
use s3lite_ports::cmd::object_api_interface::{
    BucketOptions, DeleteBucketOptions, MakeBucketOptions, ObjectOptions, WalkOptions,
};
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_kernel::domain::kernel::miscutil::ItemOrErr;
use s3lite_types::cmd::{
    BucketInfo, CompletePart, DataUsageInfo, FileInfo, ListMultipartsInfo,
    ListObjectVersionsInfo, ListObjectsInfo, ListObjectsV2Info, ListPartsInfo, MultipartInfo,
    NewMultipartUploadResult, ObjectInfo, PartInfo, StorageInfo,
};
use s3lite_types::reloc::erasure::{CopyObjectPlan, HealObjectFn, HealthOptions, HealthResult, ObjectLockRequest};
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete};
use crate::admin_types;
use crate::s3_client::pkg::tags;
use anyhow::{Error, Result};
use std::sync::Arc;
use s3lite_ctx::Ctx;
use async_trait::async_trait;
use s3lite_ports::ports::object::ObjectRef;
use s3lite_ports::ports::object::BucketPrefix;
use s3lite_ports::ports::object::UploadRef;
use s3lite_ports::ports::object::PartRef;
use s3lite_ports::ports::object::PartsPage;
use s3lite_ports::ports::object::CopySpec;
use s3lite_ports::ports::object::CopyPartSpec;
use s3lite_ports::ports::object::ReadRequest;
use s3lite_ports::ports::object::ListObjectsArgs;
use s3lite_ports::ports::object::ListObjectsV2Args;
use s3lite_ports::ports::object::ListVersionsArgs;
use s3lite_ports::ports::object::ListUploadsArgs;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};

#[derive(Default)]
pub(crate) struct BatchObjects {
    pub(crate) documents: Mutex<HashMap<String, Vec<u8>>>,
    pub(crate) reads: Mutex<Vec<String>>,
    pub(crate) write_paths: Mutex<Vec<String>>,
    pub(crate) bad_reads: Mutex<HashSet<String>>,
    pub(crate) bad_writes: Mutex<HashSet<String>>,
    // The listing a walk answers with, and the buckets the store knows.
    pub(crate) listed: Mutex<Vec<ObjectInfo>>,
    pub(crate) walk_error: Mutex<bool>,
    // The walk answers that the bucket of the job is not there at all.
    pub(crate) walk_missing_bucket: Mutex<bool>,
    // The walk also reports that one of its keys could not be listed.
    pub(crate) walk_item_error: Mutex<bool>,
    pub(crate) walks: Mutex<Vec<(String, String)>>,
    pub(crate) deleted: Mutex<Vec<(String, String)>>,
    pub(crate) delete_error: Mutex<bool>,
    pub(crate) buckets: Mutex<HashSet<String>>,
    pub(crate) bucket_error: Mutex<bool>,
    // The version a key rotation reads and writes back, and what the copy it asked for was.
    pub(crate) versions: Mutex<HashMap<String, ObjectInfo>>,
    pub(crate) infos_read: Mutex<Vec<String>>,
    pub(crate) bad_infos: Mutex<HashSet<String>>,
    pub(crate) copies: Mutex<Vec<(String, ObjectInfo, ObjectOptions)>>,
    pub(crate) bad_copies: Mutex<HashSet<String>>,
}

impl BatchObjects {
    fn unused(&self) -> ! {
        panic!("batch job code called an unrelated object-layer operation")
    }
}

#[async_trait]
impl ObjectLayer for BatchObjects {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn sys_dirs(&self) -> &s3lite_kernel::domain::kernel::sysdirs::SysDirs {
        static SYS_DIRS: LazyLock<SysDirs> = LazyLock::new(SysDirs::standard);
        &SYS_DIRS
    }

    fn new_ns_lock(&self, _bucket: &str, _objects: &[&str]) -> Arc<dyn RWLocker> {
        Arc::new(BatchLock)
    }

    fn new_object_ns_lock(&self, _bucket: &str, _object: &str) -> Arc<dyn RWLocker> {
        Arc::new(BatchLock)
    }

    async fn lock_objects(
        &self,
        _ctx: &Ctx,
        _reqs: &[ObjectLockRequest],
    ) -> Result<(LockContext, Box<dyn FnOnce() + Send>)> {
        self.unused()
    }

    async fn prepare_copy_object(&self, _ctx: &Ctx, _spec: CopySpec<'_>) -> Result<CopyObjectPlan> {
        self.unused()
    }

    async fn shutdown(&self, _ctx: &Ctx) -> Result<()> {
        self.unused()
    }

    async fn ns_scanner(
        &self,
        _ctx: &Ctx,
        _updates: tokio::sync::mpsc::Sender<DataUsageInfo>,
        _want_cycle: u32,
        _scan_mode: admin_types::HealScanMode,
    ) -> Result<()> {
        self.unused()
    }

    fn backend_info(&self) -> admin_types::BackendInfo {
        self.unused()
    }

    fn legacy(&self) -> bool {
        self.unused()
    }

    async fn storage_info(&self, _ctx: &Ctx, _metrics: bool) -> StorageInfo {
        self.unused()
    }

    async fn local_storage_info(&self, _ctx: &Ctx, _metrics: bool) -> StorageInfo {
        self.unused()
    }

    async fn make_bucket(&self, _ctx: &Ctx, _bucket: &str, _options: MakeBucketOptions) -> Result<()> {
        self.unused()
    }

    async fn get_bucket_info(&self, _ctx: &Ctx, bucket: &str, _options: BucketOptions) -> Result<BucketInfo> {
        if *self.bucket_error.lock().unwrap() {
            return Err(anyhow::anyhow!("the bucket index is not readable"));
        }
        if !self.buckets.lock().unwrap().contains(bucket) {
            return Err(s3lite_types::cmd::BucketNotFound { bucket: bucket.into(), ..Default::default() }.into());
        }
        Ok(BucketInfo { name: bucket.into(), ..Default::default() })
    }

    async fn list_buckets(&self, _ctx: &Ctx, _options: BucketOptions) -> Result<Vec<BucketInfo>> {
        self.unused()
    }

    async fn delete_bucket(&self, _ctx: &Ctx, _bucket: &str, _options: DeleteBucketOptions) -> Result<()> {
        self.unused()
    }

    async fn list_objects(&self, _ctx: &Ctx, _args: ListObjectsArgs<'_>) -> Result<ListObjectsInfo> {
        self.unused()
    }

    async fn list_objects_v2(&self, _ctx: &Ctx, _args: ListObjectsV2Args<'_>) -> Result<ListObjectsV2Info> {
        self.unused()
    }

    async fn list_object_versions(&self, _ctx: &Ctx, _args: ListVersionsArgs<'_>) -> Result<ListObjectVersionsInfo> {
        self.unused()
    }

    async fn walk(
        &self,
        _ctx: &Ctx,
        scope: BucketPrefix<'_>,
        results: tokio::sync::mpsc::Sender<ItemOrErr<ObjectInfo>>,
        _options: WalkOptions,
    ) -> Result<()> {
        self.walks.lock().unwrap().push((scope.bucket.into(), scope.prefix.into()));
        if *self.walk_error.lock().unwrap() {
            return Err(anyhow::anyhow!("the walk of the meta volume failed"));
        }
        if *self.walk_missing_bucket.lock().unwrap() {
            return Err(s3lite_types::cmd::BucketNotFound { bucket: scope.bucket.into(), ..Default::default() }.into());
        }
        let items = self.listed.lock().unwrap().clone();
        for item in items {
            results.send(ItemOrErr { item, err: None }).await?;
        }
        if *self.walk_item_error.lock().unwrap() {
            results.send(ItemOrErr { item: ObjectInfo::default(), err: Some(anyhow::anyhow!("a drive is down")) }).await?;
        }
        Ok(())
    }

    async fn get_object_n_info(
        &self,
        _ctx: &Ctx,
        object: ObjectRef<'_>,
        _request: ReadRequest,
        _options: ObjectOptions,
    ) -> Result<GetObjectReader> {
        self.reads.lock().unwrap().push(object.object.to_owned());
        if self.bad_reads.lock().unwrap().contains(object.object) {
            return Err(anyhow::anyhow!("metadata read failed"));
        }
        let bytes = self.documents.lock().unwrap().get(object.object).cloned().ok_or_else(|| {
            s3lite_types::cmd::ObjectNotFound {
                bucket: object.bucket.into(), object: object.object.into(), ..Default::default()
            }
        })?;
        Ok(GetObjectReader {
            reader: Box::new(std::io::Cursor::new(bytes)),
            obj_info: ObjectInfo::default(),
            clean_up_fns: Vec::new(),
            once: std::sync::Once::new(),
        })
    }

    async fn get_object_info(&self, _ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions)
        -> Result<ObjectInfo> {
        self.infos_read.lock().unwrap().push(format!("{object}?{}", options.version_id));
        if self.bad_infos.lock().unwrap().contains(object) {
            return Err(anyhow::anyhow!("the version cannot be read"));
        }
        match self.versions.lock().unwrap().get(object) {
            Some(info) => Ok(info.clone()),
            None => Err(s3lite_types::cmd::ObjectNotFound { bucket: bucket.into(), object: object.into(), ..Default::default() }.into()),
        }
    }

    async fn put_object(
        &self,
        _ctx: &Ctx,
        object: ObjectRef<'_>,
        data: PutObjReader,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        self.write_paths.lock().unwrap().push(object.object.to_owned());
        if self.bad_writes.lock().unwrap().contains(object.object) {
            return Err(anyhow::anyhow!("metadata write failed"));
        }
        let mut bytes = Vec::new();
        let mut reader = data.reader.as_ref().expect("serialized object reader").as_ref();
        std::io::Read::read_to_end(&mut reader, &mut bytes)?;
        self.documents.lock().unwrap().insert(object.object.into(), bytes);
        Ok(ObjectInfo::default())
    }

    async fn copy_object(&self, _ctx: &Ctx, spec: CopySpec<'_>) -> Result<ObjectInfo> {
        if self.bad_copies.lock().unwrap().contains(spec.dst_object) {
            return Err(anyhow::anyhow!("the store refused the copy"));
        }
        let written = spec.src_info.clone();
        self.copies.lock().unwrap().push((spec.dst_object.into(), written.clone(), spec.dst_opts.clone()));
        Ok(written)
    }

    async fn delete_object(
        &self, _ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        assert!(options.delete_prefix && options.delete_prefix_object, "a batch document is removed by an exact prefix delete");
        self.deleted.lock().unwrap().push((bucket.into(), object.into()));
        if *self.delete_error.lock().unwrap() {
            return Err(anyhow::anyhow!("the meta volume is not writable"));
        }
        // An exact prefix delete of a document that is not there changes nothing, as in the real store.
        self.documents.lock().unwrap().remove(object);
        Ok(ObjectInfo::default())
    }

    async fn delete_objects(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _objects: Vec<ObjectToDelete>,
        _options: ObjectOptions,
    ) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        self.unused()
    }

    async fn transition_object(&self, _ctx: &Ctx, _bucket: &str, _object: &str, _options: ObjectOptions) -> Result<()> {
        self.unused()
    }

    async fn restore_transitioned_object(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<()> {
        self.unused()
    }

    async fn restore_request(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _options: ObjectOptions,
        _target: ObjectInfo,
    ) -> Result<RestoreRequestStatus> {
        self.unused()
    }

    async fn list_multipart_uploads(&self, _ctx: &Ctx, _args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo> {
        self.unused()
    }

    async fn new_multipart_upload(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<NewMultipartUploadResult> {
        self.unused()
    }

    async fn copy_object_part(&self, _ctx: &Ctx, _spec: CopyPartSpec<'_>) -> Result<PartInfo> {
        self.unused()
    }

    async fn put_object_part(
        &self,
        _ctx: &Ctx,
        _part: PartRef<'_>,
        _data: PutObjReader,
        _options: ObjectOptions,
    ) -> Result<PartInfo> {
        self.unused()
    }

    async fn get_multipart_info(
        &self,
        _ctx: &Ctx,
        _upload: UploadRef<'_>,
        _options: ObjectOptions,
    ) -> Result<MultipartInfo> {
        self.unused()
    }

    async fn list_object_parts(
        &self,
        _ctx: &Ctx,
        _upload: UploadRef<'_>,
        _page: PartsPage,
        _options: ObjectOptions,
    ) -> Result<ListPartsInfo> {
        self.unused()
    }

    async fn abort_multipart_upload(&self, _ctx: &Ctx, _upload: UploadRef<'_>, _options: ObjectOptions) -> Result<()> {
        self.unused()
    }

    async fn complete_multipart_upload(
        &self,
        _ctx: &Ctx,
        _upload: UploadRef<'_>,
        _uploaded_parts: Vec<CompletePart>,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        self.unused()
    }

    fn get_disks(&self, _pool_idx: i32, _set_idx: i32) -> Result<Vec<Arc<dyn StorageAPI>>> {
        self.unused()
    }

    fn set_drive_counts(&self) -> Vec<i32> {
        self.unused()
    }

    async fn heal_format(&self, _ctx: &Ctx, _dry_run: bool) -> Result<admin_types::HealResultItem> {
        self.unused()
    }

    async fn heal_bucket(
        &self, _ctx: &Ctx, _bucket: &str, _options: admin_types::HealOpts,
    ) -> Result<admin_types::HealResultItem> {
        self.unused()
    }

    async fn heal_object(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _version_id: &str,
        _options: admin_types::HealOpts,
    ) -> (admin_types::HealResultItem, Option<Error>) {
        self.unused()
    }

    async fn heal_objects(
        &self,
        _ctx: &Ctx,
        _scope: BucketPrefix<'_>,
        _options: admin_types::HealOpts,
        _f: HealObjectFn,
    ) -> Result<()> {
        self.unused()
    }

    async fn check_abandoned_parts(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: admin_types::HealOpts,
    ) -> Result<()> {
        self.unused()
    }

    async fn health(&self, _ctx: &Ctx, _options: HealthOptions) -> HealthResult {
        self.unused()
    }

    async fn put_object_metadata(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        self.unused()
    }

    async fn decom_tiered_object(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _file_info: FileInfo,
        _options: ObjectOptions,
    ) -> Result<()> {
        self.unused()
    }

    async fn put_object_tags(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _tags: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        self.unused()
    }

    async fn get_object_tags(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<Option<tags::Tags>> {
        self.unused()
    }

    async fn delete_object_tags(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        self.unused()
    }
}

struct BatchLock;

#[async_trait]
impl RWLocker for BatchLock {
    async fn get_lock(&self, ctx: &Ctx, _: &DynamicTimeout) -> Result<LockContext> {
        if let Some(reason) = ctx.err() {
            return Err(reason.into());
        }
        Ok(LockContext { ctx: ctx.child(), cancel: None })
    }

    fn unlock_exclusive(&self, lock: LockContext) {
        lock.context().cancel();
    }

    async fn get_r_lock(&self, _: &Ctx, _: &DynamicTimeout) -> Result<LockContext> {
        panic!("scanner leadership requires an exclusive lock")
    }

    fn r_unlock(&self, _: LockContext) {
        panic!("scanner leadership requires an exclusive lock")
    }
}
