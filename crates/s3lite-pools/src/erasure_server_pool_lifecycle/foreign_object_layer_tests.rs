//! An object layer that is not the erasure server pools: what a caller that asks the object layer for the pools gets when
//! it was handed another one. Every call of the port stops the test, because no test of this crate makes one.
#![allow(unused_variables, clippy::too_many_arguments)]
use anyhow::{Error, Result};
use async_trait::async_trait;
use crate::admin_types;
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
use crate::s3_client::pkg::tags;
use s3lite_types::cmd::{
    BucketInfo, CompletePart, DataUsageInfo, FileInfo, ListMultipartsInfo, ListObjectVersionsInfo, ListObjectsInfo, ListObjectsV2Info, ListPartsInfo,
    MultipartInfo, NewMultipartUploadResult, ObjectInfo, PartInfo, StorageInfo,
};
use s3lite_types::reloc::erasure::{CopyObjectPlan, HealObjectFn, HealthOptions, HealthResult, ObjectLockRequest};
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete};
use std::sync::Arc;
use super::version_lock::recheck_read_expiry;
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::internal::bucket::lifecycle;

/// An object layer of a node that has no erasure pools.
pub(crate) struct ForeignObjects;

#[async_trait]
impl ObjectLayer for ForeignObjects {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn sys_dirs(&self) -> &s3lite_kernel::domain::kernel::sysdirs::SysDirs {
        static SYS: std::sync::OnceLock<s3lite_kernel::domain::kernel::sysdirs::SysDirs> = std::sync::OnceLock::new();
        SYS.get_or_init(|| s3lite_kernel::domain::kernel::sysdirs::SysDirs::new(".s3lite.sys").unwrap())
    }
    fn new_ns_lock(&self, bucket: &str, objects: &[&str]) -> Arc<dyn RWLocker> {
        unreachable!("the object layer of this test is not asked for new_ns_lock")
    }
    fn new_object_ns_lock(&self, bucket: &str, object: &str) -> Arc<dyn RWLocker> {
        unreachable!("the object layer of this test is not asked for new_object_ns_lock")
    }
    async fn lock_objects(
        &self, ctx: &Ctx, reqs: &[ObjectLockRequest], ) -> Result<(LockContext, Box<dyn FnOnce() + Send>)> {
        unreachable!("the object layer of this test is not asked for lock_objects")
    }
    async fn prepare_copy_object(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<CopyObjectPlan> {
        unreachable!("the object layer of this test is not asked for prepare_copy_object")
    }
    async fn shutdown(&self, ctx: &Ctx) -> Result<()> {
        unreachable!("the object layer of this test is not asked for shutdown")
    }
    async fn ns_scanner(
        &self, ctx: &Ctx, updates: tokio::sync::mpsc::Sender<DataUsageInfo>, want_cycle: u32, scan_mode: admin_types::HealScanMode, ) -> Result<()> {
        unreachable!("the object layer of this test is not asked for ns_scanner")
    }
    fn backend_info(&self) -> admin_types::BackendInfo {
        unreachable!("the object layer of this test is not asked for backend_info")
    }
    fn legacy(&self) -> bool {
        unreachable!("the object layer of this test is not asked for legacy")
    }
    async fn storage_info(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        unreachable!("the object layer of this test is not asked for storage_info")
    }
    async fn local_storage_info(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        unreachable!("the object layer of this test is not asked for local_storage_info")
    }
    async fn make_bucket(&self, ctx: &Ctx, bucket: &str, options: MakeBucketOptions) -> Result<()> {
        unreachable!("the object layer of this test is not asked for make_bucket")
    }
    async fn get_bucket_info(&self, ctx: &Ctx, bucket: &str, options: BucketOptions) -> Result<BucketInfo> {
        unreachable!("the object layer of this test is not asked for get_bucket_info")
    }
    async fn list_buckets(&self, ctx: &Ctx, options: BucketOptions) -> Result<Vec<BucketInfo>> {
        unreachable!("the object layer of this test is not asked for list_buckets")
    }
    async fn delete_bucket(&self, ctx: &Ctx, bucket: &str, options: DeleteBucketOptions) -> Result<()> {
        unreachable!("the object layer of this test is not asked for delete_bucket")
    }
    async fn list_objects(&self, ctx: &Ctx, args: ListObjectsArgs<'_>) -> Result<ListObjectsInfo> {
        unreachable!("the object layer of this test is not asked for list_objects")
    }
    async fn list_objects_v2(&self, ctx: &Ctx, args: ListObjectsV2Args<'_>) -> Result<ListObjectsV2Info> {
        unreachable!("the object layer of this test is not asked for list_objects_v2")
    }
    async fn list_object_versions(&self, ctx: &Ctx, args: ListVersionsArgs<'_>) -> Result<ListObjectVersionsInfo> {
        unreachable!("the object layer of this test is not asked for list_object_versions")
    }
    async fn walk(
        &self, ctx: &Ctx, scope: BucketPrefix<'_>, results: tokio::sync::mpsc::Sender<ItemOrErr<ObjectInfo>>, options: WalkOptions, ) -> Result<()> {
        unreachable!("the object layer of this test is not asked for walk")
    }
    async fn get_object_n_info(
        &self, ctx: &Ctx, object: ObjectRef<'_>, request: ReadRequest, options: ObjectOptions, ) -> Result<GetObjectReader> {
        unreachable!("the object layer of this test is not asked for get_object_n_info")
    }
    async fn get_object_info(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        unreachable!("the object layer of this test is not asked for get_object_info")
    }
    async fn put_object(
        &self, ctx: &Ctx, object: ObjectRef<'_>, data: PutObjReader, options: ObjectOptions, ) -> Result<ObjectInfo> {
        unreachable!("the object layer of this test is not asked for put_object")
    }
    async fn copy_object(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<ObjectInfo> {
        unreachable!("the object layer of this test is not asked for copy_object")
    }
    async fn delete_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        unreachable!("the object layer of this test is not asked for delete_object")
    }
    async fn delete_objects(
        &self, ctx: &Ctx, bucket: &str, objects: Vec<ObjectToDelete>, options: ObjectOptions, ) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        unreachable!("the object layer of this test is not asked for delete_objects")
    }
    async fn transition_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<()> {
        unreachable!("the object layer of this test is not asked for transition_object")
    }
    async fn restore_transitioned_object(
        &self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions, ) -> Result<()> {
        unreachable!("the object layer of this test is not asked for restore_transitioned_object")
    }
    async fn restore_request(
        &self, ctx: &Ctx, object: ObjectRef<'_>, options: ObjectOptions, target: ObjectInfo, ) -> Result<RestoreRequestStatus> {
        unreachable!("the object layer of this test is not asked for restore_request")
    }
    async fn list_multipart_uploads(&self, ctx: &Ctx, args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo> {
        unreachable!("the object layer of this test is not asked for list_multipart_uploads")
    }
    async fn new_multipart_upload(
        &self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions, ) -> Result<NewMultipartUploadResult> {
        unreachable!("the object layer of this test is not asked for new_multipart_upload")
    }
    async fn copy_object_part(&self, ctx: &Ctx, spec: CopyPartSpec<'_>) -> Result<PartInfo> {
        unreachable!("the object layer of this test is not asked for copy_object_part")
    }
    async fn put_object_part(
        &self, ctx: &Ctx, part: PartRef<'_>, data: PutObjReader, options: ObjectOptions, ) -> Result<PartInfo> {
        unreachable!("the object layer of this test is not asked for put_object_part")
    }
    async fn get_multipart_info(
        &self, ctx: &Ctx, upload: UploadRef<'_>, options: ObjectOptions, ) -> Result<MultipartInfo> {
        unreachable!("the object layer of this test is not asked for get_multipart_info")
    }
    async fn list_object_parts(
        &self, ctx: &Ctx, upload: UploadRef<'_>, page: PartsPage, options: ObjectOptions, ) -> Result<ListPartsInfo> {
        unreachable!("the object layer of this test is not asked for list_object_parts")
    }
    async fn abort_multipart_upload(&self, ctx: &Ctx, upload: UploadRef<'_>, options: ObjectOptions) -> Result<()> {
        unreachable!("the object layer of this test is not asked for abort_multipart_upload")
    }
    async fn complete_multipart_upload(
        &self, ctx: &Ctx, upload: UploadRef<'_>, uploaded_parts: Vec<CompletePart>, options: ObjectOptions, ) -> Result<ObjectInfo> {
        unreachable!("the object layer of this test is not asked for complete_multipart_upload")
    }
    fn get_disks(&self, pool_idx: i32, set_idx: i32) -> Result<Vec<Arc<dyn StorageAPI>>> {
        unreachable!("the object layer of this test is not asked for get_disks")
    }
    fn set_drive_counts(&self) -> Vec<i32> {
        unreachable!("the object layer of this test is not asked for set_drive_counts")
    }
    async fn heal_format(&self, ctx: &Ctx, dry_run: bool) -> Result<admin_types::HealResultItem> {
        unreachable!("the object layer of this test is not asked for heal_format")
    }
    async fn heal_bucket(&self, ctx: &Ctx, bucket: &str, options: admin_types::HealOpts) -> Result<admin_types::HealResultItem> {
        unreachable!("the object layer of this test is not asked for heal_bucket")
    }
    async fn heal_object(
        &self, ctx: &Ctx, object: ObjectRef<'_>, version_id: &str, options: admin_types::HealOpts, ) -> (admin_types::HealResultItem, Option<Error>) {
        unreachable!("the object layer of this test is not asked for heal_object")
    }
    async fn heal_objects(
        &self, ctx: &Ctx, scope: BucketPrefix<'_>, options: admin_types::HealOpts, f: HealObjectFn, ) -> Result<()> {
        unreachable!("the object layer of this test is not asked for heal_objects")
    }
    async fn check_abandoned_parts(
        &self, ctx: &Ctx, bucket: &str, object: &str, options: admin_types::HealOpts, ) -> Result<()> {
        unreachable!("the object layer of this test is not asked for check_abandoned_parts")
    }
    async fn health(&self, ctx: &Ctx, options: HealthOptions) -> HealthResult {
        unreachable!("the object layer of this test is not asked for health")
    }
    async fn put_object_metadata(
        &self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions, ) -> Result<ObjectInfo> {
        unreachable!("the object layer of this test is not asked for put_object_metadata")
    }
    async fn decom_tiered_object(
        &self, ctx: &Ctx, object: ObjectRef<'_>, file_info: FileInfo, options: ObjectOptions, ) -> Result<()> {
        unreachable!("the object layer of this test is not asked for decom_tiered_object")
    }
    async fn put_object_tags(
        &self, ctx: &Ctx, object: ObjectRef<'_>, tags: &str, options: ObjectOptions, ) -> Result<ObjectInfo> {
        unreachable!("the object layer of this test is not asked for put_object_tags")
    }
    async fn get_object_tags(
        &self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions, ) -> Result<Option<tags::Tags>> {
        unreachable!("the object layer of this test is not asked for get_object_tags")
    }
    async fn delete_object_tags(
        &self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions, ) -> Result<ObjectInfo> {
        unreachable!("the object layer of this test is not asked for delete_object_tags")
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_read_handed_an_object_layer_that_is_not_the_pools_keeps_what_it_read_and_asks_the_layer_nothing() {
    let (pools, _) = writable_pools(1, 4);
    let layer: Arc<dyn ObjectLayer> = Arc::new(ForeignObjects);
    let info = ObjectInfo { bucket: WRITABLE_BUCKET.into(), name: WRITABLE_OBJECT.into(), version_id: "1".into(), ..Default::default() };
    let event = lifecycle::Event { action: lifecycle::DELETE_ACTION, ..Default::default() };

    let (kept, kept_event) = recheck_read_expiry(pools.deps.app, &Ctx::background(), &layer, info.clone(), event).await;

    assert_eq!((kept.name, kept.version_id), (info.name, info.version_id));
    assert_eq!(kept_event.action, lifecycle::DELETE_ACTION, "the event is the one the read brought");
}
