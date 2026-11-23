use s3lite_ports::ports::locking::RWLocker;
// Rust-only: Go satisfies the ObjectLayer interface structurally; here the trait is
// implemented by forwarding to the inherent erasureServerPools methods (inherent
// methods win method resolution, so `self.X(..)` below is the inherent one).
use anyhow::Result;
use crate::erasure_server_pool::part_01_macro_method_value::ErasureServerPools;
use s3lite_heal::heal_bucket;
use s3lite_ilm::transition_object;
use s3lite_kernel::domain::kernel::miscutil::ItemOrErr;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_multipart::erasure_multipart::{
    ErasureObjectsErasureMultipart4, ErasureObjectsErasureMultipart5,
    ErasureObjectsErasureMultipart6, ErasureObjectsErasureMultipart8,
};
use s3lite_multipart::erasure_multipart::complete_upload::ErasureObjectsErasureMultipart1;
use s3lite_ports::cmd::engine_vocab::RestoreRequestStatus;
use s3lite_ports::cmd::object_api_interface::{DeleteBucketOptions, MakeBucketOptions, ObjectOptions, WalkOptions};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::{
    BucketPrefix, CopyPartSpec, CopySpec, ListObjectsArgs, ListObjectsV2Args, ListUploadsArgs,
    ListVersionsArgs, ObjectLayer, ObjectRef, PartRef, PartsPage, ReadRequest, UploadRef,
};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_service_core::cmd::{ObjRef, ObjectDeleter, ObjectIO, new_ns_lock};
use s3lite_service_core::cmd::hub_ports::{ClusterStorageInfo, PoolInventory};
use s3lite_types::cmd::{
    BucketInfo, CompletePart, FileInfo, ListMultipartsInfo, ListObjectVersionsInfo,
    ListObjectsInfo, ListObjectsV2Info, ListPartsInfo, MultipartInfo, NewMultipartUploadResult,
    ObjectInfo, PartInfo, StorageInfo,
};
use s3lite_types::cmd::bucket_options::BucketOptions;
use s3lite_types::cmd::data_usage_utils::DataUsageInfo;
use s3lite_types::prelude::Error;
use s3lite_types::reloc::erasure::{CopyObjectPlan, HealObjectFn, HealthOptions, HealthResult, ObjectLockRequest};
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete};
use s3lite_xl_storage::host::XlStorageHost;
use std::sync::Arc;
use base64::Engine as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_metacache::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use s3lite_ctx::Ctx;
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
        self.prepare_copy_object(ctx, &spec).await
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
        self.list_objects(ctx, args).await
    }
    async fn list_objects_v2(&self, ctx: &Ctx, args: ListObjectsV2Args<'_>) -> Result<ListObjectsV2Info> {
        self.list_objects_v2(ctx, args).await
    }
    async fn list_object_versions(&self, ctx: &Ctx, args: ListVersionsArgs<'_>) -> Result<ListObjectVersionsInfo> {
        self.list_object_versions(ctx, args).await
    }
    async fn walk(&self, ctx: &Ctx, scope: BucketPrefix<'_>, results: tokio::sync::mpsc::Sender<ItemOrErr<ObjectInfo>>, options: WalkOptions) -> Result<()> {
        self.walk(ctx, scope, results, options).await
    }

    async fn get_object_n_info(&self, ctx: &Ctx, obj: ObjectRef<'_>, request: ReadRequest, options: ObjectOptions) -> Result<GetObjectReader> {
        self.get_object_n_info(ctx, obj, request, options).await
    }
    async fn get_object_info(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        self.get_object_info(ctx, bucket, object, options).await
    }
    async fn put_object(&self, ctx: &Ctx, obj: ObjectRef<'_>, data: PutObjReader, options: ObjectOptions) -> Result<ObjectInfo> {
        let mut data = data;
        self.put_object(ctx, obj, &mut data, options).await
    }
    async fn copy_object(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<ObjectInfo> {
        self.copy_object(ctx, spec).await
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
        self.restore_request(ctx, ObjRef { bucket, object }, options, &target).await
    }

    async fn list_multipart_uploads(&self, ctx: &Ctx, args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo> {
        self.list_multipart_uploads(ctx, args).await
    }
    async fn new_multipart_upload(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<NewMultipartUploadResult> {
        self.new_multipart_upload(ctx, bucket, object, options).await
    }
    async fn copy_object_part(&self, ctx: &Ctx, spec: CopyPartSpec<'_>) -> Result<PartInfo> {
        self.copy_object_part(ctx, spec).await
    }
    async fn put_object_part(&self, ctx: &Ctx, part: PartRef<'_>, data: PutObjReader, options: ObjectOptions) -> Result<PartInfo> {
        let mut data = data;
        self.put_object_part(ctx, part, &mut data, options).await
    }
    async fn get_multipart_info(&self, ctx: &Ctx, upload: UploadRef<'_>, options: ObjectOptions) -> Result<MultipartInfo> {
        self.get_multipart_info(ctx, upload, options).await
    }
    async fn list_object_parts(&self, ctx: &Ctx, upload: UploadRef<'_>, page: PartsPage, options: ObjectOptions) -> Result<ListPartsInfo> {
        self.list_object_parts(ctx, upload, page, options).await
    }
    async fn abort_multipart_upload(&self, ctx: &Ctx, upload: UploadRef<'_>, options: ObjectOptions) -> Result<()> {
        self.abort_multipart_upload(ctx, upload, options).await
    }
    async fn complete_multipart_upload(&self, ctx: &Ctx, upload: UploadRef<'_>, uploaded_parts: Vec<CompletePart>, options: ObjectOptions) -> Result<ObjectInfo> {
        self.complete_multipart_upload(ctx, upload, uploaded_parts, options).await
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
        self.heal_object(ctx, obj, version_id, options).await
    }
    async fn heal_objects(&self, ctx: &Ctx, scope: BucketPrefix<'_>, options: admin_types::HealOpts, f: HealObjectFn) -> Result<()> {
        self.heal_objects(ctx, scope, options, f).await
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
        self.decom_tiered_object(ctx, obj, file_info, options).await
    }

    async fn put_object_tags(&self, ctx: &Ctx, obj: ObjectRef<'_>, tags: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        self.put_object_tags(ctx, obj, tags, options).await
    }
    async fn get_object_tags(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<Option<tags::Tags>> {
        self.get_object_tags(ctx, bucket, object, options).await.map(Some)
    }
    async fn delete_object_tags(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        self.delete_object_tags(ctx, bucket, object, options).await
    }
}
