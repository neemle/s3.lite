use crate::admin_types;
use crate::s3_client::pkg::tags;
use anyhow::{Error, Result};
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::{miscutil::ItemOrErr, sysdirs::SysDirs};
use s3lite_ports::cmd::{DeleteBucketOptions, MakeBucketOptions, ObjectOptions, WalkOptions, engine_vocab::RestoreRequestStatus};
use s3lite_ports::ports::{locking::RWLocker, object::*, storage::StorageAPI};
use s3lite_types::cmd::{
    BucketInfo, BucketOptions, CompletePart, DataUsageInfo, FileInfo, ListMultipartsInfo, ListObjectVersionsInfo,
    ListObjectsInfo, ListObjectsV2Info, ListPartsInfo, MultipartInfo, NewMultipartUploadResult, ObjectInfo, PartInfo,
    StorageInfo,
};
use s3lite_types::reloc::{
    erasure::{CopyObjectPlan, HealObjectFn, HealthOptions, HealthResult, ObjectLockRequest},
    locking::LockContext, readers::{GetObjectReader, PutObjReader}, usage::{DeletedObject, ObjectToDelete},
};
use std::sync::Arc;
use tokio::sync::mpsc::Sender;

pub(crate) struct ListingObjects(pub(crate) SysDirs);

#[async_trait]
impl ObjectLayer for ListingObjects {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn sys_dirs(&self) -> &SysDirs { &self.0 }
    fn new_ns_lock(&self, _: &str, _: &[&str]) -> Arc<dyn RWLocker> { panic!("unexpected namespace lock") }
    fn new_object_ns_lock(&self, _: &str, _: &str) -> Arc<dyn RWLocker> { panic!("unexpected object lock") }
    async fn lock_objects(&self, _: &Ctx, _: &[ObjectLockRequest]) -> Result<(LockContext, Box<dyn FnOnce() + Send>)> { panic!("unexpected object locks") }
    async fn prepare_copy_object(&self, _: &Ctx, _: CopySpec<'_>) -> Result<CopyObjectPlan> { panic!("unexpected copy preparation") }
    async fn shutdown(&self, _: &Ctx) -> Result<()> { panic!("unexpected object shutdown") }
    async fn ns_scanner(&self, _: &Ctx, _: Sender<DataUsageInfo>, _: u32, _: admin_types::HealScanMode) -> Result<()> { panic!("unexpected scan") }
    fn backend_info(&self) -> admin_types::BackendInfo { panic!("unexpected backend query") }
    fn legacy(&self) -> bool { panic!("unexpected placement algorithm query") }
    async fn storage_info(&self, _: &Ctx, _: bool) -> StorageInfo { panic!("unexpected storage query") }
    async fn local_storage_info(&self, _: &Ctx, _: bool) -> StorageInfo { panic!("unexpected local storage query") }
    async fn make_bucket(&self, _: &Ctx, _: &str, _: MakeBucketOptions) -> Result<()> { panic!("unexpected bucket creation") }
    async fn get_bucket_info(&self, _: &Ctx, _: &str, _: BucketOptions) -> Result<BucketInfo> { panic!("unexpected bucket lookup") }
    async fn list_buckets(&self, _: &Ctx, _: BucketOptions) -> Result<Vec<BucketInfo>> { panic!("unexpected bucket listing") }
    async fn delete_bucket(&self, _: &Ctx, _: &str, _: DeleteBucketOptions) -> Result<()> { panic!("unexpected bucket deletion") }
    async fn list_objects(&self, _: &Ctx, _: ListObjectsArgs<'_>) -> Result<ListObjectsInfo> { panic!("unexpected v1 listing") }
    async fn list_objects_v2(&self, _: &Ctx, _: ListObjectsV2Args<'_>) -> Result<ListObjectsV2Info> { panic!("unexpected v2 listing") }
    async fn list_object_versions(&self, _: &Ctx, _: ListVersionsArgs<'_>) -> Result<ListObjectVersionsInfo> { panic!("unexpected version listing") }
    async fn walk(&self, _: &Ctx, _: BucketPrefix<'_>, _: Sender<ItemOrErr<ObjectInfo>>, _: WalkOptions) -> Result<()> { panic!("unexpected object walk") }
    async fn get_object_n_info(&self, _: &Ctx, _: ObjectRef<'_>, _: ReadRequest, _: ObjectOptions) -> Result<GetObjectReader> { panic!("unexpected object read") }
    async fn get_object_info(&self, _: &Ctx, _: &str, _: &str, _: ObjectOptions) -> Result<ObjectInfo> { panic!("unexpected object lookup") }
    async fn put_object(&self, _: &Ctx, _: ObjectRef<'_>, _: PutObjReader, _: ObjectOptions) -> Result<ObjectInfo> { panic!("unexpected object write") }
    async fn copy_object(&self, _: &Ctx, _: CopySpec<'_>) -> Result<ObjectInfo> { panic!("unexpected copy") }
    async fn delete_object(&self, _: &Ctx, _: &str, _: &str, _: ObjectOptions) -> Result<ObjectInfo> { panic!("unexpected object deletion") }
    async fn delete_objects(&self, _: &Ctx, _: &str, _: Vec<ObjectToDelete>, _: ObjectOptions) -> (Vec<DeletedObject>, Vec<Option<Error>>) { panic!("unexpected bulk deletion") }
    async fn transition_object(&self, _: &Ctx, _: &str, _: &str, _: ObjectOptions) -> Result<()> { panic!("unexpected tier transition") }
    async fn restore_transitioned_object(&self, _: &Ctx, _: &str, _: &str, _: ObjectOptions) -> Result<()> { panic!("unexpected tier restore") }
    async fn restore_request(&self, _: &Ctx, _: ObjectRef<'_>, _: ObjectOptions, _: ObjectInfo) -> Result<RestoreRequestStatus> { panic!("unexpected restore request") }
    async fn list_multipart_uploads(&self, _: &Ctx, _: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo> { panic!("unexpected multipart listing") }
    async fn new_multipart_upload(&self, _: &Ctx, _: &str, _: &str, _: ObjectOptions) -> Result<NewMultipartUploadResult> { panic!("unexpected multipart creation") }
    async fn copy_object_part(&self, _: &Ctx, _: CopyPartSpec<'_>) -> Result<PartInfo> { panic!("unexpected part copy") }
    async fn put_object_part(&self, _: &Ctx, _: PartRef<'_>, _: PutObjReader, _: ObjectOptions) -> Result<PartInfo> { panic!("unexpected part put") }
    async fn get_multipart_info(&self, _: &Ctx, _: UploadRef<'_>, _: ObjectOptions) -> Result<MultipartInfo> { panic!("unexpected upload lookup") }
    async fn list_object_parts(&self, _: &Ctx, _: UploadRef<'_>, _: PartsPage, _: ObjectOptions) -> Result<ListPartsInfo> { panic!("unexpected part listing") }
    async fn abort_multipart_upload(&self, _: &Ctx, _: UploadRef<'_>, _: ObjectOptions) -> Result<()> { panic!("unexpected upload abort") }
    async fn complete_multipart_upload(&self, _: &Ctx, _: UploadRef<'_>, _: Vec<CompletePart>, _: ObjectOptions) -> Result<ObjectInfo> { panic!("unexpected upload completion") }
    fn get_disks(&self, _: i32, _: i32) -> Result<Vec<Arc<dyn StorageAPI>>> { panic!("unexpected disk lookup") }
    fn set_drive_counts(&self) -> Vec<i32> { panic!("unexpected drive topology query") }
    async fn heal_format(&self, _: &Ctx, _: bool) -> Result<admin_types::HealResultItem> { panic!("unexpected format heal") }
    async fn heal_bucket(&self, _: &Ctx, _: &str, _: admin_types::HealOpts) -> Result<admin_types::HealResultItem> { panic!("unexpected bucket heal") }
    async fn heal_object(&self, _: &Ctx, _: ObjectRef<'_>, _: &str, _: admin_types::HealOpts) -> (admin_types::HealResultItem, Option<Error>) { panic!("unexpected object heal") }
    async fn heal_objects(&self, _: &Ctx, _: BucketPrefix<'_>, _: admin_types::HealOpts, _: HealObjectFn) -> Result<()> { panic!("unexpected bulk heal") }
    async fn check_abandoned_parts(&self, _: &Ctx, _: &str, _: &str, _: admin_types::HealOpts) -> Result<()> { panic!("unexpected part cleanup") }
    async fn health(&self, _: &Ctx, _: HealthOptions) -> HealthResult { panic!("unexpected health query") }
    async fn put_object_metadata(&self, _: &Ctx, _: &str, _: &str, _: ObjectOptions) -> Result<ObjectInfo> { panic!("unexpected metadata write") }
    async fn decom_tiered_object(&self, _: &Ctx, _: ObjectRef<'_>, _: FileInfo, _: ObjectOptions) -> Result<()> { panic!("unexpected tier decommission") }
    async fn put_object_tags(&self, _: &Ctx, _: ObjectRef<'_>, _: &str, _: ObjectOptions) -> Result<ObjectInfo> { panic!("unexpected tags write") }
    async fn get_object_tags(&self, _: &Ctx, _: &str, _: &str, _: ObjectOptions) -> Result<Option<tags::Tags>> { panic!("unexpected tags read") }
    async fn delete_object_tags(&self, _: &Ctx, _: &str, _: &str, _: ObjectOptions) -> Result<ObjectInfo> { panic!("unexpected tags deletion") }
}
