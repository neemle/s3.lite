use crate::cmd::*;
use crate::prelude::*;
use crate::admin_types;
use crate::s3_client::pkg::tags;
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::StorageAPI;
use crate::cmd::tests::server::Reply;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use crate::cmd::tests::faulty_objects::refused_lock::RefusedLock;

pub(crate) struct FaultyObjects {
    pub(super) inner: Arc<dyn ObjectLayer>,
    /// The calls still to pass for each method that fails after them.
    pub(super) failing: parking_lot::Mutex<HashMap<&'static str, usize>>,
    /// The number of calls so far (of the methods that can fail) and the number of the one call that fails.
    pub(super) calls: AtomicUsize,
    pub(super) nth: AtomicUsize,
    /// The layer says a bucket is made without making it.
    pub(super) pretend_buckets: std::sync::atomic::AtomicBool,
    /// The locks of the layer cannot be taken.
    pub(super) failing_locks: std::sync::atomic::AtomicBool,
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
        if self.failing_locks.load(Ordering::SeqCst) {
            return Arc::new(RefusedLock);
        }
        self.inner.new_ns_lock(bucket, objects)
    }
    fn new_object_ns_lock(&self, bucket: &str, object: &str) -> Arc<dyn RWLocker> {
        self.inner.new_object_ns_lock(bucket, object)
    }
    async fn lock_objects(&self, ctx: &Ctx, reqs: &[ObjectLockRequest]) -> Result<(LockContext, Box<dyn FnOnce() + Send>)> {
        if let Some(error) = self.injected("lock_objects") {
            return Err(error);
        }
        self.inner.lock_objects(ctx, reqs).await
    }
    async fn prepare_copy_object(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<CopyObjectPlan> {
        if let Some(error) = self.injected("prepare_copy_object") {
            return Err(error);
        }
        self.inner.prepare_copy_object(ctx, spec).await
    }
    async fn shutdown(&self, ctx: &Ctx) -> Result<()> {
        if let Some(error) = self.injected("shutdown") {
            return Err(error);
        }
        self.inner.shutdown(ctx).await
    }
    async fn ns_scanner(&self, ctx: &Ctx, updates: tokio::sync::mpsc::Sender<DataUsageInfo>, want_cycle: u32, scan_mode: admin_types::HealScanMode) -> Result<()> {
        if let Some(error) = self.injected("ns_scanner") {
            return Err(error);
        }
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
        if let Some(error) = self.injected("make_bucket") {
            return Err(error);
        }
        if self.pretend_buckets.load(Ordering::SeqCst) {
            return Ok(());
        }
        self.inner.make_bucket(ctx, bucket, options).await
    }
    async fn get_bucket_info(&self, ctx: &Ctx, bucket: &str, options: BucketOptions) -> Result<BucketInfo> {
        if let Some(error) = self.injected("get_bucket_info") {
            return Err(error);
        }
        self.inner.get_bucket_info(ctx, bucket, options).await
    }
    async fn list_buckets(&self, ctx: &Ctx, options: BucketOptions) -> Result<Vec<BucketInfo>> {
        if let Some(error) = self.injected("list_buckets") {
            return Err(error);
        }
        self.inner.list_buckets(ctx, options).await
    }
    async fn delete_bucket(&self, ctx: &Ctx, bucket: &str, options: DeleteBucketOptions) -> Result<()> {
        if let Some(error) = self.injected("delete_bucket") {
            return Err(error);
        }
        self.inner.delete_bucket(ctx, bucket, options).await
    }
    async fn list_objects(&self, ctx: &Ctx, args: ListObjectsArgs<'_>) -> Result<ListObjectsInfo> {
        if let Some(error) = self.injected("list_objects") {
            return Err(error);
        }
        self.inner.list_objects(ctx, args).await
    }
    async fn list_objects_v2(&self, ctx: &Ctx, args: ListObjectsV2Args<'_>) -> Result<ListObjectsV2Info> {
        if let Some(error) = self.injected("list_objects_v2") {
            return Err(error);
        }
        self.inner.list_objects_v2(ctx, args).await
    }
    async fn list_object_versions(&self, ctx: &Ctx, args: ListVersionsArgs<'_>) -> Result<ListObjectVersionsInfo> {
        if let Some(error) = self.injected("list_object_versions") {
            return Err(error);
        }
        self.inner.list_object_versions(ctx, args).await
    }
    async fn walk(&self, ctx: &Ctx, scope: BucketPrefix<'_>, results: tokio::sync::mpsc::Sender<ItemOrErr<ObjectInfo>>, options: WalkOptions) -> Result<()> {
        if let Some(error) = self.injected("walk") {
            return Err(error);
        }
        self.inner.walk(ctx, scope, results, options).await
    }
    async fn get_object_n_info(&self, ctx: &Ctx, object: ObjectRef<'_>, request: ReadRequest, options: ObjectOptions) -> Result<GetObjectReader> {
        if let Some(error) = self.injected("get_object_n_info") {
            return Err(error);
        }
        ObjectLayer::get_object_n_info(&*self.inner, ctx, object, request, options).await
    }
    async fn get_object_info(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        if let Some(error) = self.injected("get_object_info") {
            return Err(error);
        }
        self.inner.get_object_info(ctx, bucket, object, options).await
    }
    async fn put_object(&self, ctx: &Ctx, object: ObjectRef<'_>, data: PutObjReader, options: ObjectOptions) -> Result<ObjectInfo> {
        if let Some(error) = self.injected("put_object") {
            return Err(error);
        }
        ObjectLayer::put_object(&*self.inner, ctx, object, data, options).await
    }
    async fn copy_object(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<ObjectInfo> {
        if let Some(error) = self.injected("copy_object") {
            return Err(error);
        }
        self.inner.copy_object(ctx, spec).await
    }
    async fn delete_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        if let Some(error) = self.injected("delete_object") {
            return Err(error);
        }
        ObjectLayer::delete_object(&*self.inner, ctx, bucket, object, options).await
    }
    async fn delete_objects(&self, ctx: &Ctx, bucket: &str, objects: Vec<ObjectToDelete>, options: ObjectOptions) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        self.inner.delete_objects(ctx, bucket, objects, options).await
    }
    async fn transition_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<()> {
        if let Some(error) = self.injected("transition_object") {
            return Err(error);
        }
        self.inner.transition_object(ctx, bucket, object, options).await
    }
    async fn restore_transitioned_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<()> {
        if let Some(error) = self.injected("restore_transitioned_object") {
            return Err(error);
        }
        self.inner.restore_transitioned_object(ctx, bucket, object, options).await
    }
    async fn restore_request(&self, ctx: &Ctx, object: ObjectRef<'_>, options: ObjectOptions, target: ObjectInfo) -> Result<RestoreRequestStatus> {
        if let Some(error) = self.injected("restore_request") {
            return Err(error);
        }
        self.inner.restore_request(ctx, object, options, target).await
    }
    async fn list_multipart_uploads(&self, ctx: &Ctx, args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo> {
        if let Some(error) = self.injected("list_multipart_uploads") {
            return Err(error);
        }
        self.inner.list_multipart_uploads(ctx, args).await
    }
    async fn new_multipart_upload(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<NewMultipartUploadResult> {
        if let Some(error) = self.injected("new_multipart_upload") {
            return Err(error);
        }
        self.inner.new_multipart_upload(ctx, bucket, object, options).await
    }
    async fn copy_object_part(&self, ctx: &Ctx, spec: CopyPartSpec<'_>) -> Result<PartInfo> {
        if let Some(error) = self.injected("copy_object_part") {
            return Err(error);
        }
        self.inner.copy_object_part(ctx, spec).await
    }
    async fn put_object_part(&self, ctx: &Ctx, part: PartRef<'_>, data: PutObjReader, options: ObjectOptions) -> Result<PartInfo> {
        if let Some(error) = self.injected("put_object_part") {
            return Err(error);
        }
        self.inner.put_object_part(ctx, part, data, options).await
    }
    async fn get_multipart_info(&self, ctx: &Ctx, upload: UploadRef<'_>, options: ObjectOptions) -> Result<MultipartInfo> {
        if let Some(error) = self.injected("get_multipart_info") {
            return Err(error);
        }
        self.inner.get_multipart_info(ctx, upload, options).await
    }
    async fn list_object_parts(&self, ctx: &Ctx, upload: UploadRef<'_>, page: PartsPage, options: ObjectOptions) -> Result<ListPartsInfo> {
        if let Some(error) = self.injected("list_object_parts") {
            return Err(error);
        }
        self.inner.list_object_parts(ctx, upload, page, options).await
    }
    async fn abort_multipart_upload(&self, ctx: &Ctx, upload: UploadRef<'_>, options: ObjectOptions) -> Result<()> {
        if let Some(error) = self.injected("abort_multipart_upload") {
            return Err(error);
        }
        self.inner.abort_multipart_upload(ctx, upload, options).await
    }
    async fn complete_multipart_upload(&self, ctx: &Ctx, upload: UploadRef<'_>, uploaded_parts: Vec<CompletePart>, options: ObjectOptions) -> Result<ObjectInfo> {
        if let Some(error) = self.injected("complete_multipart_upload") {
            return Err(error);
        }
        self.inner.complete_multipart_upload(ctx, upload, uploaded_parts, options).await
    }
    fn get_disks(&self, pool_idx: i32, set_idx: i32) -> Result<Vec<Arc<dyn StorageAPI>>> {
        self.inner.get_disks(pool_idx, set_idx)
    }
    fn set_drive_counts(&self) -> Vec<i32> {
        self.inner.set_drive_counts()
    }
    async fn heal_format(&self, ctx: &Ctx, dry_run: bool) -> Result<admin_types::HealResultItem> {
        if let Some(error) = self.injected("heal_format") {
            return Err(error);
        }
        self.inner.heal_format(ctx, dry_run).await
    }
    async fn heal_bucket(&self, ctx: &Ctx, bucket: &str, options: admin_types::HealOpts) -> Result<admin_types::HealResultItem> {
        if let Some(error) = self.injected("heal_bucket") {
            return Err(error);
        }
        self.inner.heal_bucket(ctx, bucket, options).await
    }
    async fn heal_object(&self, ctx: &Ctx, object: ObjectRef<'_>, version_id: &str, options: admin_types::HealOpts) -> (admin_types::HealResultItem, Option<Error>) {
        self.inner.heal_object(ctx, object, version_id, options).await
    }
    async fn heal_objects(&self, ctx: &Ctx, scope: BucketPrefix<'_>, options: admin_types::HealOpts, f: HealObjectFn) -> Result<()> {
        if let Some(error) = self.injected("heal_objects") {
            return Err(error);
        }
        self.inner.heal_objects(ctx, scope, options, f).await
    }
    async fn check_abandoned_parts(&self, ctx: &Ctx, bucket: &str, object: &str, options: admin_types::HealOpts) -> Result<()> {
        if let Some(error) = self.injected("check_abandoned_parts") {
            return Err(error);
        }
        self.inner.check_abandoned_parts(ctx, bucket, object, options).await
    }
    async fn health(&self, ctx: &Ctx, options: HealthOptions) -> HealthResult {
        self.inner.health(ctx, options).await
    }
    async fn put_object_metadata(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        if let Some(error) = self.injected("put_object_metadata") {
            return Err(error);
        }
        self.inner.put_object_metadata(ctx, bucket, object, options).await
    }
    async fn decom_tiered_object(&self, ctx: &Ctx, object: ObjectRef<'_>, file_info: FileInfo, options: ObjectOptions) -> Result<()> {
        if let Some(error) = self.injected("decom_tiered_object") {
            return Err(error);
        }
        self.inner.decom_tiered_object(ctx, object, file_info, options).await
    }
    async fn put_object_tags(&self, ctx: &Ctx, object: ObjectRef<'_>, tags: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        if let Some(error) = self.injected("put_object_tags") {
            return Err(error);
        }
        self.inner.put_object_tags(ctx, object, tags, options).await
    }
    async fn get_object_tags(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<Option<tags::Tags>> {
        if let Some(error) = self.injected("get_object_tags") {
            return Err(error);
        }
        self.inner.get_object_tags(ctx, bucket, object, options).await
    }
    async fn delete_object_tags(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        if let Some(error) = self.injected("delete_object_tags") {
            return Err(error);
        }
        self.inner.delete_object_tags(ctx, bucket, object, options).await
    }
}
