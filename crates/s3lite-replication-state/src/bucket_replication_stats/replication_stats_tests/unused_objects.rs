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
use crate::prelude::{Error, Result};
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

pub(super) struct UnusedObjects;

impl UnusedObjects {
    fn unused(&self) -> ! {
        panic!("replication statistics do not access object storage")
    }
}

#[async_trait]
impl ObjectLayer for UnusedObjects {
    fn as_any(&self) -> &dyn std::any::Any {
        self.unused()
    }

    fn sys_dirs(&self) -> &s3lite_kernel::domain::kernel::sysdirs::SysDirs {
        self.unused()
    }

    fn new_ns_lock(&self, _bucket: &str, _objects: &[&str]) -> Arc<dyn RWLocker> {
        self.unused()
    }

    fn new_object_ns_lock(&self, _bucket: &str, _object: &str) -> Arc<dyn RWLocker> {
        self.unused()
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

    async fn get_bucket_info(&self, _ctx: &Ctx, _bucket: &str, _options: BucketOptions) -> Result<BucketInfo> {
        self.unused()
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
        _scope: BucketPrefix<'_>,
        _results: tokio::sync::mpsc::Sender<ItemOrErr<ObjectInfo>>,
        _options: WalkOptions,
    ) -> Result<()> {
        self.unused()
    }

    async fn get_object_n_info(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _request: ReadRequest,
        _options: ObjectOptions,
    ) -> Result<GetObjectReader> {
        self.unused()
    }

    async fn get_object_info(&self, _ctx: &Ctx, _bucket: &str, _object: &str, _options: ObjectOptions)
        -> Result<ObjectInfo> {
        self.unused()
    }

    async fn put_object(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _data: PutObjReader,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        self.unused()
    }

    async fn copy_object(&self, _ctx: &Ctx, _spec: CopySpec<'_>) -> Result<ObjectInfo> {
        self.unused()
    }

    async fn delete_object(
        &self, _ctx: &Ctx, _bucket: &str, _object: &str, _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        self.unused()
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
