// Rust-only: Go satisfies the ObjectLayer interface structurally; here the trait is
// implemented by forwarding to the inherent erasureServerPools methods (inherent
// methods win method resolution, so `self.X(..)` below is the inherent one).
use super::super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use super::*;
use async_trait::async_trait;
use crate::s3_client::pkg::tags;
use crate::admin_types;

#[async_trait]
impl ObjectLayer for ErasureServerPools {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn sys_dirs(&self) -> &SysDirs {
        &self.deps.sys
    }

    fn new_ns_lock(&self, bucket: &str, objects: &[&str]) -> Arc<dyn RWLocker> {
        self.new_ns_lock(bucket, objects)
    }
    fn new_object_ns_lock(&self, bucket: &str, object: &str) -> Arc<dyn RWLocker> {
        self.new_object_ns_lock(bucket, object)
    }
    async fn lock_objects(&self, ctx: &Ctx, reqs: &[ObjectLockRequest]) -> Result<(LockContext, Box<dyn FnOnce() + Send>)> {
        self.lock_objects(ctx, reqs.to_vec()).await
    }
    async fn prepare_copy_object(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<CopyObjectPlan> {
        let src_bucket = spec.src_bucket;
        let src_object = spec.src_object;
        let dst_bucket = spec.dst_bucket;
        let dst_object = spec.dst_object;
        let src_info = spec.src_info;
        let src_opts = spec.src_opts;
        let dst_opts = spec.dst_opts;
        self.prepare_copy_object(ctx, src_bucket, src_object, dst_bucket, dst_object, &src_info, &src_opts, &dst_opts).await
    }

    async fn shutdown(&self, ctx: &Ctx) -> Result<()> {
        self.shutdown(ctx).await
    }
    async fn ns_scanner(&self, ctx: &Ctx, updates: tokio::sync::mpsc::Sender<DataUsageInfo>, want_cycle: u32, scan_mode: admin_types::HealScanMode) -> Result<()> {
        self.ns_scanner(ctx, updates, want_cycle, scan_mode).await
    }
    fn backend_info(&self) -> admin_types::BackendInfo {
        self.backend_info()
    }
    fn legacy(&self) -> bool {
        self.legacy()
    }
    async fn storage_info(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        self.storage_info(ctx, metrics).await
    }
    async fn local_storage_info(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        self.local_storage_info(ctx, metrics).await
    }

    async fn make_bucket(&self, ctx: &Ctx, bucket: &str, options: MakeBucketOptions) -> Result<()> {
        self.make_bucket(ctx, bucket, options).await
    }
    async fn get_bucket_info(&self, ctx: &Ctx, bucket: &str, options: BucketOptions) -> Result<BucketInfo> {
        self.get_bucket_info(ctx, bucket, options).await
    }
    async fn list_buckets(&self, ctx: &Ctx, options: BucketOptions) -> Result<Vec<BucketInfo>> {
        self.list_buckets(ctx, options).await
    }
    async fn delete_bucket(&self, ctx: &Ctx, bucket: &str, options: DeleteBucketOptions) -> Result<()> {
        self.delete_bucket(ctx, bucket, options).await
    }
    async fn list_objects(&self, ctx: &Ctx, args: ListObjectsArgs<'_>) -> Result<ListObjectsInfo> {
        let bucket = args.bucket;
        let prefix = args.prefix;
        let marker = args.marker;
        let delimiter = args.delimiter;
        let max_keys = args.max_keys;
        self.list_objects(ctx, bucket, prefix, marker, delimiter, max_keys).await
    }
    async fn list_objects_v2(&self, ctx: &Ctx, args: ListObjectsV2Args<'_>) -> Result<ListObjectsV2Info> {
        let bucket = args.bucket;
        let prefix = args.prefix;
        let continuation_token = args.continuation_token;
        let delimiter = args.delimiter;
        let max_keys = args.max_keys;
        let fetch_owner = args.fetch_owner;
        let start_after = args.start_after;
        self.list_objects_v2(ctx, bucket, prefix, continuation_token, delimiter, max_keys, fetch_owner, start_after).await
    }
    async fn list_object_versions(&self, ctx: &Ctx, args: ListVersionsArgs<'_>) -> Result<ListObjectVersionsInfo> {
        let bucket = args.bucket;
        let prefix = args.prefix;
        let marker = args.marker;
        let version_marker = args.version_marker;
        let delimiter = args.delimiter;
        let max_keys = args.max_keys;
        self.list_object_versions(ctx, bucket, prefix, marker, version_marker, delimiter, max_keys).await
    }
    async fn walk(&self, ctx: &Ctx, scope: BucketPrefix<'_>, results: tokio::sync::mpsc::Sender<ItemOrErr<ObjectInfo>>, options: WalkOptions) -> Result<()> {
        let bucket = scope.bucket;
        let prefix = scope.prefix;
        self.walk(ctx, bucket, prefix, results, options).await
    }

    async fn get_object_n_info(&self, ctx: &Ctx, obj: ObjectRef<'_>, request: ReadRequest, options: ObjectOptions) -> Result<GetObjectReader> {
        let bucket = obj.bucket;
        let object = obj.object;
        let rs = request.rs;
        self.get_object_n_info(ctx, bucket, object, rs.as_ref(), request.headers, options).await
    }
    async fn get_object_info(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        self.get_object_info(ctx, bucket, object, options).await
    }
    async fn put_object(&self, ctx: &Ctx, obj: ObjectRef<'_>, data: PutObjReader, options: ObjectOptions) -> Result<ObjectInfo> {
        let bucket = obj.bucket;
        let object = obj.object;
        let mut data = data;
        self.put_object(ctx, bucket, object, &mut data, options).await
    }
    async fn copy_object(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<ObjectInfo> {
        let src_bucket = spec.src_bucket;
        let src_object = spec.src_object;
        let dest_bucket = spec.dst_bucket;
        let dest_object = spec.dst_object;
        let src_info = spec.src_info;
        let src_opts = spec.src_opts;
        let dst_opts = spec.dst_opts;
        self.copy_object(ctx, src_bucket, src_object, dest_bucket, dest_object, src_info, src_opts, dst_opts).await
    }
    async fn delete_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        self.delete_object(ctx, bucket, object, options).await
    }
    async fn delete_objects(&self, ctx: &Ctx, bucket: &str, objects: Vec<ObjectToDelete>, options: ObjectOptions) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        self.delete_objects(ctx, bucket, objects, options).await
    }
    async fn transition_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<()> {
        self.transition_object(ctx, bucket, object, options).await
    }
    async fn restore_transitioned_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<()> {
        self.restore_transitioned_object(ctx, bucket, object, options).await
    }
    async fn restore_request(&self, ctx: &Ctx, obj: ObjectRef<'_>, options: ObjectOptions, target: ObjectInfo) -> Result<RestoreRequestStatus> {
        let bucket = obj.bucket;
        let object = obj.object;
        self.restore_request(ctx, bucket, object, options, &target).await
    }

    async fn list_multipart_uploads(&self, ctx: &Ctx, args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo> {
        let bucket = args.bucket;
        let prefix = args.prefix;
        let key_marker = args.key_marker;
        let upload_id_marker = args.upload_id_marker;
        let delimiter = args.delimiter;
        let max_uploads = args.max_uploads;
        self.list_multipart_uploads(ctx, bucket, prefix, key_marker, upload_id_marker, delimiter, max_uploads).await
    }
    async fn new_multipart_upload(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<NewMultipartUploadResult> {
        self.new_multipart_upload(ctx, bucket, object, options).await
    }
    async fn copy_object_part(&self, ctx: &Ctx, spec: CopyPartSpec<'_>) -> Result<PartInfo> {
        let src_bucket = spec.copy.src_bucket;
        let src_object = spec.copy.src_object;
        let dest_bucket = spec.copy.dst_bucket;
        let dest_object = spec.copy.dst_object;
        let upload_id = spec.upload_id;
        let part_id = spec.part_id;
        let start_offset = spec.start_offset;
        let length = spec.length;
        let src_info = spec.copy.src_info;
        let src_opts = spec.copy.src_opts;
        let dst_opts = spec.copy.dst_opts;
        let mut src_info = src_info;
        self.copy_object_part(ctx, src_bucket, src_object, dest_bucket, dest_object, upload_id, part_id, start_offset, length, &mut src_info, src_opts, dst_opts).await
    }
    async fn put_object_part(&self, ctx: &Ctx, part: PartRef<'_>, data: PutObjReader, options: ObjectOptions) -> Result<PartInfo> {
        let bucket = part.upload.bucket;
        let object = part.upload.object;
        let upload_id = part.upload.upload_id;
        let part_id = part.part_id;
        let mut data = data;
        self.put_object_part(ctx, bucket, object, upload_id, part_id, &mut data, options).await
    }
    async fn get_multipart_info(&self, ctx: &Ctx, upload: UploadRef<'_>, options: ObjectOptions) -> Result<MultipartInfo> {
        let bucket = upload.bucket;
        let object = upload.object;
        let upload_id = upload.upload_id;
        self.get_multipart_info(ctx, bucket, object, upload_id, options).await
    }
    async fn list_object_parts(&self, ctx: &Ctx, upload: UploadRef<'_>, page: PartsPage, options: ObjectOptions) -> Result<ListPartsInfo> {
        let bucket = upload.bucket;
        let object = upload.object;
        let upload_id = upload.upload_id;
        let part_number_marker = page.part_number_marker;
        let max_parts = page.max_parts;
        self.list_object_parts(ctx, bucket, object, upload_id, part_number_marker, max_parts, options).await
    }
    async fn abort_multipart_upload(&self, ctx: &Ctx, upload: UploadRef<'_>, options: ObjectOptions) -> Result<()> {
        let bucket = upload.bucket;
        let object = upload.object;
        let upload_id = upload.upload_id;
        self.abort_multipart_upload(ctx, bucket, object, upload_id, options).await
    }
    async fn complete_multipart_upload(&self, ctx: &Ctx, upload: UploadRef<'_>, uploaded_parts: Vec<CompletePart>, options: ObjectOptions) -> Result<ObjectInfo> {
        let bucket = upload.bucket;
        let object = upload.object;
        let upload_id = upload.upload_id;
        self.complete_multipart_upload(ctx, bucket, object, upload_id, uploaded_parts, options).await
    }

    fn get_disks(&self, pool_idx: i32, set_idx: i32) -> Result<Vec<Arc<dyn StorageAPI>>> {
        let disks = self.get_disks(pool_idx as usize, set_idx as usize)?;
        Ok(disks.into_iter().flatten().collect())
    }
    fn set_drive_counts(&self) -> Vec<i32> {
        self.set_drive_counts()
    }

    async fn heal_format(&self, ctx: &Ctx, dry_run: bool) -> Result<admin_types::HealResultItem> {
        self.heal_format(ctx, dry_run).await
    }
    async fn heal_bucket(&self, ctx: &Ctx, bucket: &str, options: admin_types::HealOpts) -> Result<admin_types::HealResultItem> {
        self.heal_bucket(ctx, bucket, options).await
    }
    async fn heal_object(&self, ctx: &Ctx, obj: ObjectRef<'_>, version_id: &str, options: admin_types::HealOpts) -> (admin_types::HealResultItem, Option<Error>) {
        let bucket = obj.bucket;
        let object = obj.object;
        self.heal_object(ctx, bucket, object, version_id, options).await
    }
    async fn heal_objects(&self, ctx: &Ctx, scope: BucketPrefix<'_>, options: admin_types::HealOpts, f: HealObjectFn) -> Result<()> {
        let bucket = scope.bucket;
        let prefix = scope.prefix;
        self.heal_objects(ctx, bucket, prefix, options, f).await
    }
    async fn check_abandoned_parts(&self, ctx: &Ctx, bucket: &str, object: &str, options: admin_types::HealOpts) -> Result<()> {
        self.check_abandoned_parts(ctx, bucket, object, options).await
    }

    async fn health(&self, ctx: &Ctx, options: HealthOptions) -> HealthResult {
        self.health(ctx, options).await
    }

    async fn put_object_metadata(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        self.put_object_metadata(ctx, bucket, object, options).await
    }
    async fn decom_tiered_object(&self, ctx: &Ctx, obj: ObjectRef<'_>, file_info: FileInfo, options: ObjectOptions) -> Result<()> {
        let bucket = obj.bucket;
        let object = obj.object;
        self.decom_tiered_object(ctx, bucket, object, file_info, options).await
    }

    async fn put_object_tags(&self, ctx: &Ctx, obj: ObjectRef<'_>, tags: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        let bucket = obj.bucket;
        let object = obj.object;
        self.put_object_tags(ctx, bucket, object, tags, options).await
    }
    async fn get_object_tags(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<Option<tags::Tags>> {
        self.get_object_tags(ctx, bucket, object, options).await.map(Some)
    }
    async fn delete_object_tags(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        self.delete_object_tags(ctx, bucket, object, options).await
    }
}
