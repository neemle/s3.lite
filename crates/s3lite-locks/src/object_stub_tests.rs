//! A test double of the object layer for the tests that only need its namespace lock: `new_ns_lock` hands out the lock the test
//! gives it, and every other method of the port stops the test (this crate does not call them).
#![allow(unused_variables, clippy::too_many_arguments)]
use anyhow::{Error, Result};
use async_trait::async_trait;
use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::miscutil::ItemOrErr;
use s3lite_ports::cmd::engine_vocab::RestoreRequestStatus;
use s3lite_ports::cmd::object_api_interface::{BucketOptions, DeleteBucketOptions, MakeBucketOptions, ObjectOptions, WalkOptions};
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ports::ports::object::{
    BucketPrefix, CopyPartSpec, CopySpec, ListObjectsArgs, ListObjectsV2Args, ListUploadsArgs, ListVersionsArgs, ObjectLayer, ObjectRef, PartRef,
    PartsPage, ReadRequest, UploadRef,
};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_s3client::pkg::tags;
use s3lite_types::cmd::{
    BucketInfo, CompletePart, DataUsageInfo, FileInfo, ListMultipartsInfo, ListObjectVersionsInfo, ListObjectsInfo, ListObjectsV2Info, ListPartsInfo,
    MultipartInfo, NewMultipartUploadResult, ObjectInfo, PartInfo, StorageInfo,
};
use s3lite_types::reloc::erasure::{CopyObjectPlan, HealObjectFn, HealthOptions, HealthResult, ObjectLockRequest};
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete};
use std::sync::{Arc, Mutex};

/// An object layer whose namespace lock is the one given; the names asked for are recorded.
pub(crate) struct LockOnlyObjects {
    pub(crate) locker: Arc<dyn RWLocker>,
    pub(crate) asked: Mutex<Vec<String>>,
}

#[async_trait]
impl ObjectLayer for LockOnlyObjects {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn sys_dirs(&self) -> &s3lite_kernel::domain::kernel::sysdirs::SysDirs {
        static SYS: std::sync::OnceLock<s3lite_kernel::domain::kernel::sysdirs::SysDirs> = std::sync::OnceLock::new();
        SYS.get_or_init(|| s3lite_kernel::domain::kernel::sysdirs::SysDirs::new(".s3lite.sys").unwrap())
    }
    fn new_ns_lock(&self, bucket: &str, objects: &[&str]) -> Arc<dyn RWLocker> {
        self.asked.lock().unwrap().push(format!("{bucket} {}", objects.join(",")));
        self.locker.clone()
    }
    fn new_object_ns_lock(&self, bucket: &str, object: &str) -> Arc<dyn RWLocker> {
        unreachable!("this test does not call new_object_ns_lock")
    }
    async fn lock_objects(
        &self, ctx: &Ctx, reqs: &[ObjectLockRequest], ) -> Result<(LockContext, Box<dyn FnOnce() + Send>)> {
        unreachable!("this test does not call lock_objects")
    }
    async fn prepare_copy_object(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<CopyObjectPlan> {
        unreachable!("this test does not call prepare_copy_object")
    }
    async fn shutdown(&self, ctx: &Ctx) -> Result<()> {
        unreachable!("this test does not call shutdown")
    }
    async fn ns_scanner(
        &self, ctx: &Ctx, updates: tokio::sync::mpsc::Sender<DataUsageInfo>, want_cycle: u32, scan_mode: admin_types::HealScanMode, ) -> Result<()> {
        unreachable!("this test does not call ns_scanner")
    }
    fn backend_info(&self) -> admin_types::BackendInfo {
        unreachable!("this test does not call backend_info")
    }
    fn legacy(&self) -> bool {
        unreachable!("this test does not call legacy")
    }
    async fn storage_info(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        unreachable!("this test does not call storage_info")
    }
    async fn local_storage_info(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        unreachable!("this test does not call local_storage_info")
    }
    async fn make_bucket(&self, ctx: &Ctx, bucket: &str, options: MakeBucketOptions) -> Result<()> {
        unreachable!("this test does not call make_bucket")
    }
    async fn get_bucket_info(&self, ctx: &Ctx, bucket: &str, options: BucketOptions) -> Result<BucketInfo> {
        unreachable!("this test does not call get_bucket_info")
    }
    async fn list_buckets(&self, ctx: &Ctx, options: BucketOptions) -> Result<Vec<BucketInfo>> {
        unreachable!("this test does not call list_buckets")
    }
    async fn delete_bucket(&self, ctx: &Ctx, bucket: &str, options: DeleteBucketOptions) -> Result<()> {
        unreachable!("this test does not call delete_bucket")
    }
    async fn list_objects(&self, ctx: &Ctx, args: ListObjectsArgs<'_>) -> Result<ListObjectsInfo> {
        unreachable!("this test does not call list_objects")
    }
    async fn list_objects_v2(&self, ctx: &Ctx, args: ListObjectsV2Args<'_>) -> Result<ListObjectsV2Info> {
        unreachable!("this test does not call list_objects_v2")
    }
    async fn list_object_versions(&self, ctx: &Ctx, args: ListVersionsArgs<'_>) -> Result<ListObjectVersionsInfo> {
        unreachable!("this test does not call list_object_versions")
    }
    async fn walk(
        &self, ctx: &Ctx, scope: BucketPrefix<'_>, results: tokio::sync::mpsc::Sender<ItemOrErr<ObjectInfo>>, options: WalkOptions, ) -> Result<()> {
        unreachable!("this test does not call walk")
    }
    async fn get_object_n_info(
        &self, ctx: &Ctx, object: ObjectRef<'_>, request: ReadRequest, options: ObjectOptions, ) -> Result<GetObjectReader> {
        unreachable!("this test does not call get_object_n_info")
    }
    async fn get_object_info(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        unreachable!("this test does not call get_object_info")
    }
    async fn put_object(
        &self, ctx: &Ctx, object: ObjectRef<'_>, data: PutObjReader, options: ObjectOptions, ) -> Result<ObjectInfo> {
        unreachable!("this test does not call put_object")
    }
    async fn copy_object(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<ObjectInfo> {
        unreachable!("this test does not call copy_object")
    }
    async fn delete_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        unreachable!("this test does not call delete_object")
    }
    async fn delete_objects(
        &self, ctx: &Ctx, bucket: &str, objects: Vec<ObjectToDelete>, options: ObjectOptions, ) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        unreachable!("this test does not call delete_objects")
    }
    async fn transition_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<()> {
        unreachable!("this test does not call transition_object")
    }
    async fn restore_transitioned_object(
        &self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions, ) -> Result<()> {
        unreachable!("this test does not call restore_transitioned_object")
    }
    async fn restore_request(
        &self, ctx: &Ctx, object: ObjectRef<'_>, options: ObjectOptions, target: ObjectInfo, ) -> Result<RestoreRequestStatus> {
        unreachable!("this test does not call restore_request")
    }
    async fn list_multipart_uploads(&self, ctx: &Ctx, args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo> {
        unreachable!("this test does not call list_multipart_uploads")
    }
    async fn new_multipart_upload(
        &self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions, ) -> Result<NewMultipartUploadResult> {
        unreachable!("this test does not call new_multipart_upload")
    }
    async fn copy_object_part(&self, ctx: &Ctx, spec: CopyPartSpec<'_>) -> Result<PartInfo> {
        unreachable!("this test does not call copy_object_part")
    }
    async fn put_object_part(
        &self, ctx: &Ctx, part: PartRef<'_>, data: PutObjReader, options: ObjectOptions, ) -> Result<PartInfo> {
        unreachable!("this test does not call put_object_part")
    }
    async fn get_multipart_info(
        &self, ctx: &Ctx, upload: UploadRef<'_>, options: ObjectOptions, ) -> Result<MultipartInfo> {
        unreachable!("this test does not call get_multipart_info")
    }
    async fn list_object_parts(
        &self, ctx: &Ctx, upload: UploadRef<'_>, page: PartsPage, options: ObjectOptions, ) -> Result<ListPartsInfo> {
        unreachable!("this test does not call list_object_parts")
    }
    async fn abort_multipart_upload(&self, ctx: &Ctx, upload: UploadRef<'_>, options: ObjectOptions) -> Result<()> {
        unreachable!("this test does not call abort_multipart_upload")
    }
    async fn complete_multipart_upload(
        &self, ctx: &Ctx, upload: UploadRef<'_>, uploaded_parts: Vec<CompletePart>, options: ObjectOptions, ) -> Result<ObjectInfo> {
        unreachable!("this test does not call complete_multipart_upload")
    }
    fn get_disks(&self, pool_idx: i32, set_idx: i32) -> Result<Vec<Arc<dyn StorageAPI>>> {
        unreachable!("this test does not call get_disks")
    }
    fn set_drive_counts(&self) -> Vec<i32> {
        unreachable!("this test does not call set_drive_counts")
    }
    async fn heal_format(&self, ctx: &Ctx, dry_run: bool) -> Result<admin_types::HealResultItem> {
        unreachable!("this test does not call heal_format")
    }
    async fn heal_bucket(&self, ctx: &Ctx, bucket: &str, options: admin_types::HealOpts) -> Result<admin_types::HealResultItem> {
        unreachable!("this test does not call heal_bucket")
    }
    async fn heal_object(
        &self, ctx: &Ctx, object: ObjectRef<'_>, version_id: &str, options: admin_types::HealOpts, ) -> (admin_types::HealResultItem, Option<Error>) {
        unreachable!("this test does not call heal_object")
    }
    async fn heal_objects(
        &self, ctx: &Ctx, scope: BucketPrefix<'_>, options: admin_types::HealOpts, f: HealObjectFn, ) -> Result<()> {
        unreachable!("this test does not call heal_objects")
    }
    async fn check_abandoned_parts(
        &self, ctx: &Ctx, bucket: &str, object: &str, options: admin_types::HealOpts, ) -> Result<()> {
        unreachable!("this test does not call check_abandoned_parts")
    }
    async fn health(&self, ctx: &Ctx, options: HealthOptions) -> HealthResult {
        unreachable!("this test does not call health")
    }
    async fn put_object_metadata(
        &self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions, ) -> Result<ObjectInfo> {
        unreachable!("this test does not call put_object_metadata")
    }
    async fn decom_tiered_object(
        &self, ctx: &Ctx, object: ObjectRef<'_>, file_info: FileInfo, options: ObjectOptions, ) -> Result<()> {
        unreachable!("this test does not call decom_tiered_object")
    }
    async fn put_object_tags(
        &self, ctx: &Ctx, object: ObjectRef<'_>, tags: &str, options: ObjectOptions, ) -> Result<ObjectInfo> {
        unreachable!("this test does not call put_object_tags")
    }
    async fn get_object_tags(
        &self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions, ) -> Result<Option<tags::Tags>> {
        unreachable!("this test does not call get_object_tags")
    }
    async fn delete_object_tags(
        &self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions, ) -> Result<ObjectInfo> {
        unreachable!("this test does not call delete_object_tags")
    }
}
