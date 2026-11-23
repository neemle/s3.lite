use crate::tests::Reply;
use anyhow::{Error, Result, anyhow};
use async_trait::async_trait;
use parking_lot::Mutex;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::miscutil::ItemOrErr;
use s3lite_ports::cmd::engine_vocab::RestoreRequestStatus;
use s3lite_ports::cmd::object_api_interface::{DeleteBucketOptions, MakeBucketOptions, ObjectOptions, WalkOptions};
use s3lite_ports::ports::object::{
    BucketPrefix, CopyPartSpec, CopySpec, ListObjectsArgs, ListObjectsV2Args, ListUploadsArgs,
    ListVersionsArgs, ObjectLayer, ObjectRef, PartRef, PartsPage, ReadRequest, UploadRef,
};
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_services::admin_types;
use s3lite_services::cmd::AppState;
use s3lite_types::cmd::{
    BucketInfo, CompletePart, FileInfo, ListMultipartsInfo, ListObjectVersionsInfo,
    ListObjectsInfo, ListObjectsV2Info, ListPartsInfo, MultipartInfo, NewMultipartUploadResult,
    ObjectInfo, PartInfo, StorageInfo,
};
use s3lite_types::cmd::bucket_options::BucketOptions;
use s3lite_types::cmd::data_usage_utils::DataUsageInfo;
use s3lite_types::reloc::erasure::{CopyObjectPlan, HealObjectFn, HealthOptions, HealthResult, ObjectLockRequest};
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

pub(crate) struct FaultyObjects {
    pub(super) inner: Arc<dyn ObjectLayer>,
    /// The calls still to pass for each method that fails after them.
    pub(super) failing: Mutex<HashMap<&'static str, usize>>,
    /// The calls of a method that fail with an error of the test's own making.
    pub(super) custom: Mutex<HashMap<&'static str, Arc<dyn Fn() -> Error + Send + Sync>>>,
    /// The number of versions the layer reports for the object a write made (0: what it knows, which is none).
    pub(super) versions: AtomicUsize,
    /// The number of calls so far (of the methods that can fail) and the number of the one call that fails.
    pub(super) calls: AtomicUsize,
    pub(super) nth: AtomicUsize,
}

#[async_trait]
impl ObjectLayer for FaultyObjects {
    fn as_any(&self) -> &dyn std::any::Any {
        self.inner.as_any()
    }
    fn sys_dirs(&self) -> &s3lite_kernel::domain::kernel::sysdirs::SysDirs {
        self.inner.sys_dirs()
    }
    fn new_ns_lock(&self, bucket: &str, objects: &[&str]) -> Arc<dyn RWLocker> {
        self.inner.new_ns_lock(bucket, objects)
    }
    fn new_object_ns_lock(&self, bucket: &str, object: &str) -> Arc<dyn RWLocker> {
        self.inner.new_object_ns_lock(bucket, object)
    }
    async fn lock_objects(&self, ctx: &Ctx, reqs: &[ObjectLockRequest]) -> Result<(LockContext, Box<dyn FnOnce() + Send>)> {
        if let Some(error) = self.injected(ctx, "lock_objects") {
            return Err(error);
        }
        self.inner.lock_objects(ctx, reqs).await
    }
    async fn prepare_copy_object(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<CopyObjectPlan> {
        if let Some(error) = self.injected(ctx, "prepare_copy_object") {
            return Err(error);
        }
        self.inner.prepare_copy_object(ctx, spec).await
    }
    async fn shutdown(&self, ctx: &Ctx) -> Result<()> {
        self.inner.shutdown(ctx).await
    }
    async fn ns_scanner(&self, ctx: &Ctx, updates: tokio::sync::mpsc::Sender<DataUsageInfo>, want_cycle: u32, scan_mode: admin_types::HealScanMode) -> Result<()> {
        self.inner.ns_scanner(ctx, updates, want_cycle, scan_mode).await
    }
    fn backend_info(&self) -> admin_types::BackendInfo {
        self.inner.backend_info()
    }
    fn legacy(&self) -> bool {
        self.inner.legacy()
    }
    async fn storage_info(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        self.inner.storage_info(ctx, metrics).await
    }
    async fn local_storage_info(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        self.inner.local_storage_info(ctx, metrics).await
    }
    async fn make_bucket(&self, ctx: &Ctx, bucket: &str, options: MakeBucketOptions) -> Result<()> {
        if let Some(error) = self.injected(ctx, "make_bucket") {
            return Err(error);
        }
        self.inner.make_bucket(ctx, bucket, options).await
    }
    async fn get_bucket_info(&self, ctx: &Ctx, bucket: &str, options: BucketOptions) -> Result<BucketInfo> {
        if let Some(error) = self.injected(ctx, "get_bucket_info") {
            return Err(error);
        }
        self.inner.get_bucket_info(ctx, bucket, options).await
    }
    async fn list_buckets(&self, ctx: &Ctx, options: BucketOptions) -> Result<Vec<BucketInfo>> {
        if let Some(error) = self.injected(ctx, "list_buckets") {
            return Err(error);
        }
        self.inner.list_buckets(ctx, options).await
    }
    async fn delete_bucket(&self, ctx: &Ctx, bucket: &str, options: DeleteBucketOptions) -> Result<()> {
        if let Some(error) = self.injected(ctx, "delete_bucket") {
            return Err(error);
        }
        self.inner.delete_bucket(ctx, bucket, options).await
    }
    async fn list_objects(&self, ctx: &Ctx, args: ListObjectsArgs<'_>) -> Result<ListObjectsInfo> {
        if let Some(error) = self.injected(ctx, "list_objects") {
            return Err(error);
        }
        self.inner.list_objects(ctx, args).await
    }
    async fn list_objects_v2(&self, ctx: &Ctx, args: ListObjectsV2Args<'_>) -> Result<ListObjectsV2Info> {
        if let Some(error) = self.injected(ctx, "list_objects_v2") {
            return Err(error);
        }
        self.inner.list_objects_v2(ctx, args).await
    }
    async fn list_object_versions(&self, ctx: &Ctx, args: ListVersionsArgs<'_>) -> Result<ListObjectVersionsInfo> {
        if let Some(error) = self.injected(ctx, "list_object_versions") {
            return Err(error);
        }
        self.inner.list_object_versions(ctx, args).await
    }
    async fn walk(&self, ctx: &Ctx, scope: BucketPrefix<'_>, results: tokio::sync::mpsc::Sender<ItemOrErr<ObjectInfo>>, options: WalkOptions) -> Result<()> {
        if let Some(error) = self.injected(ctx, "walk") {
            return Err(error);
        }
        self.inner.walk(ctx, scope, results, options).await
    }
    async fn get_object_n_info(&self, ctx: &Ctx, object: ObjectRef<'_>, request: ReadRequest, options: ObjectOptions) -> Result<GetObjectReader> {
        if let Some(error) = self.injected(ctx, "get_object_n_info") {
            return Err(error);
        }
        ObjectLayer::get_object_n_info(&*self.inner, ctx, object, request, options).await
    }
    async fn get_object_info(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        if let Some(error) = self.injected(ctx, "get_object_info") {
            return Err(error);
        }
        self.inner.get_object_info(ctx, bucket, object, options).await
    }
    async fn put_object(&self, ctx: &Ctx, object: ObjectRef<'_>, data: PutObjReader, options: ObjectOptions) -> Result<ObjectInfo> {
        if let Some(error) = self.injected(ctx, "put_object") {
            return Err(error);
        }
        ObjectLayer::put_object(&*self.inner, ctx, object, data, options).await.map(|written| self.counted(written))
    }
    async fn copy_object(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<ObjectInfo> {
        if let Some(error) = self.injected(ctx, "copy_object") {
            return Err(error);
        }
        self.inner.copy_object(ctx, spec).await.map(|written| self.counted(written))
    }
    async fn delete_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        if let Some(error) = self.injected(ctx, "delete_object") {
            return Err(error);
        }
        ObjectLayer::delete_object(&*self.inner, ctx, bucket, object, options).await
    }
    async fn delete_objects(&self, ctx: &Ctx, bucket: &str, objects: Vec<ObjectToDelete>, options: ObjectOptions) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        if let Some(error) = self.injected(ctx, "delete_objects") {
            let failed = objects.iter().map(|_| Some(anyhow!("{error}"))).collect();
            return (vec![DeletedObject::default(); objects.len()], failed);
        }
        self.inner.delete_objects(ctx, bucket, objects, options).await
    }
    async fn transition_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<()> {
        if let Some(error) = self.injected(ctx, "transition_object") {
            return Err(error);
        }
        self.inner.transition_object(ctx, bucket, object, options).await
    }
    async fn restore_transitioned_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<()> {
        if let Some(error) = self.injected(ctx, "restore_transitioned_object") {
            return Err(error);
        }
        self.inner.restore_transitioned_object(ctx, bucket, object, options).await
    }
    async fn restore_request(&self, ctx: &Ctx, object: ObjectRef<'_>, options: ObjectOptions, target: ObjectInfo) -> Result<RestoreRequestStatus> {
        if let Some(error) = self.injected(ctx, "restore_request") {
            return Err(error);
        }
        self.inner.restore_request(ctx, object, options, target).await
    }
    async fn list_multipart_uploads(&self, ctx: &Ctx, args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo> {
        if let Some(error) = self.injected(ctx, "list_multipart_uploads") {
            return Err(error);
        }
        self.inner.list_multipart_uploads(ctx, args).await
    }
    async fn new_multipart_upload(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<NewMultipartUploadResult> {
        if let Some(error) = self.injected(ctx, "new_multipart_upload") {
            return Err(error);
        }
        self.inner.new_multipart_upload(ctx, bucket, object, options).await
    }
    async fn copy_object_part(&self, ctx: &Ctx, spec: CopyPartSpec<'_>) -> Result<PartInfo> {
        if let Some(error) = self.injected(ctx, "copy_object_part") {
            return Err(error);
        }
        self.inner.copy_object_part(ctx, spec).await
    }
    async fn put_object_part(&self, ctx: &Ctx, part: PartRef<'_>, data: PutObjReader, options: ObjectOptions) -> Result<PartInfo> {
        if let Some(error) = self.injected(ctx, "put_object_part") {
            return Err(error);
        }
        self.inner.put_object_part(ctx, part, data, options).await
    }
    async fn get_multipart_info(&self, ctx: &Ctx, upload: UploadRef<'_>, options: ObjectOptions) -> Result<MultipartInfo> {
        if let Some(error) = self.injected(ctx, "get_multipart_info") {
            return Err(error);
        }
        self.inner.get_multipart_info(ctx, upload, options).await
    }
    async fn list_object_parts(&self, ctx: &Ctx, upload: UploadRef<'_>, page: PartsPage, options: ObjectOptions) -> Result<ListPartsInfo> {
        if let Some(error) = self.injected(ctx, "list_object_parts") {
            return Err(error);
        }
        self.inner.list_object_parts(ctx, upload, page, options).await
    }
    async fn abort_multipart_upload(&self, ctx: &Ctx, upload: UploadRef<'_>, options: ObjectOptions) -> Result<()> {
        if let Some(error) = self.injected(ctx, "abort_multipart_upload") {
            return Err(error);
        }
        self.inner.abort_multipart_upload(ctx, upload, options).await
    }
    async fn complete_multipart_upload(&self, ctx: &Ctx, upload: UploadRef<'_>, uploaded_parts: Vec<CompletePart>, options: ObjectOptions) -> Result<ObjectInfo> {
        if let Some(error) = self.injected(ctx, "complete_multipart_upload") {
            return Err(error);
        }
        self.inner.complete_multipart_upload(ctx, upload, uploaded_parts, options).await.map(|written| self.counted(written))
    }
    fn get_disks(&self, pool_idx: i32, set_idx: i32) -> Result<Vec<Arc<dyn StorageAPI>>> {
        self.inner.get_disks(pool_idx, set_idx)
    }
    fn set_drive_counts(&self) -> Vec<i32> {
        self.inner.set_drive_counts()
    }
    async fn heal_format(&self, ctx: &Ctx, dry_run: bool) -> Result<admin_types::HealResultItem> {
        self.inner.heal_format(ctx, dry_run).await
    }
    async fn heal_bucket(&self, ctx: &Ctx, bucket: &str, options: admin_types::HealOpts) -> Result<admin_types::HealResultItem> {
        self.inner.heal_bucket(ctx, bucket, options).await
    }
    async fn heal_object(&self, ctx: &Ctx, object: ObjectRef<'_>, version_id: &str, options: admin_types::HealOpts) -> (admin_types::HealResultItem, Option<Error>) {
        self.inner.heal_object(ctx, object, version_id, options).await
    }
    async fn heal_objects(&self, ctx: &Ctx, scope: BucketPrefix<'_>, options: admin_types::HealOpts, f: HealObjectFn) -> Result<()> {
        self.inner.heal_objects(ctx, scope, options, f).await
    }
    async fn check_abandoned_parts(&self, ctx: &Ctx, bucket: &str, object: &str, options: admin_types::HealOpts) -> Result<()> {
        self.inner.check_abandoned_parts(ctx, bucket, object, options).await
    }
    async fn health(&self, ctx: &Ctx, options: HealthOptions) -> HealthResult {
        self.inner.health(ctx, options).await
    }
    async fn put_object_metadata(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        if let Some(error) = self.injected(ctx, "put_object_metadata") {
            return Err(error);
        }
        self.inner.put_object_metadata(ctx, bucket, object, options).await
    }
    async fn decom_tiered_object(&self, ctx: &Ctx, object: ObjectRef<'_>, file_info: FileInfo, options: ObjectOptions) -> Result<()> {
        self.inner.decom_tiered_object(ctx, object, file_info, options).await
    }
    async fn put_object_tags(&self, ctx: &Ctx, object: ObjectRef<'_>, tags: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        if let Some(error) = self.injected(ctx, "put_object_tags") {
            return Err(error);
        }
        self.inner.put_object_tags(ctx, object, tags, options).await
    }
    async fn get_object_tags(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<Option<s3lite_services::s3_client::pkg::tags::Tags>> {
        if let Some(error) = self.injected(ctx, "get_object_tags") {
            return Err(error);
        }
        self.inner.get_object_tags(ctx, bucket, object, options).await
    }
    async fn delete_object_tags(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        if let Some(error) = self.injected(ctx, "delete_object_tags") {
            return Err(error);
        }
        self.inner.delete_object_tags(ctx, bucket, object, options).await
    }
}
