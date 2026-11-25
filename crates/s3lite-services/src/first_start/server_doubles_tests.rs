//! Doubles of what the bootstrap reaches through `ServerPorts`: an object layer that makes buckets and hands out a namespace lock,
//! that lock, and an identity store that answers the lookup of an access key and creates service accounts. Each records the
//! calls the bootstrap makes; everything the bootstrap never calls stops the test.
#![allow(unused_variables, clippy::too_many_arguments)]
use crate::domain::auth::auth;
use crate::domain::policy;
use anyhow::{anyhow, Error, Result};
use async_trait::async_trait;
use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout;
use s3lite_kernel::domain::kernel::miscutil::ItemOrErr;
use s3lite_ports::cmd::engine_vocab::RestoreRequestStatus;
use s3lite_ports::cmd::object_api_interface::{BucketOptions, DeleteBucketOptions, MakeBucketOptions, ObjectOptions, WalkOptions};
use s3lite_ports::hubs::iam::{CredentialLookup, ServiceAccountAdministration};
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ports::ports::object::{
    BucketPrefix, CopyPartSpec, CopySpec, ListObjectsArgs, ListObjectsV2Args, ListUploadsArgs, ListVersionsArgs, ObjectLayer, ObjectRef, PartRef,
    PartsPage, ReadRequest, UploadRef,
};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_s3client::pkg::tags;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{
    BucketInfo, CompletePart, DataUsageInfo, FileInfo, ListMultipartsInfo, ListObjectVersionsInfo, ListObjectsInfo, ListObjectsV2Info, ListPartsInfo,
    MultipartInfo, NewMultipartUploadResult, ObjectInfo, PartInfo, StorageInfo,
};
use s3lite_types::reloc::erasure::{CopyObjectPlan, HealObjectFn, HealthOptions, HealthResult, ObjectLockRequest};
use s3lite_types::reloc::iam::{NewServiceAccountOpts, UpdateServiceAccountOpts, UserIdentity};
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// The namespace lock of the bootstrap: it records that it was taken and released, or refuses to be taken.
#[derive(Default)]
pub(super) struct StubLocker {
    pub(super) calls: Mutex<Vec<String>>,
    pub(super) refuse: bool,
}

#[async_trait]
impl RWLocker for StubLocker {
    async fn get_lock(&self, ctx: &Ctx, timeout: &DynamicTimeout) -> Result<LockContext> {
        self.calls.lock().unwrap().push("get_lock".to_string());
        if self.refuse {
            return Err(anyhow!("lock quorum lost"));
        }
        Ok(LockContext::default())
    }
    fn unlock_exclusive(&self, lk_ctx: LockContext) {
        self.calls.lock().unwrap().push("unlock_exclusive".to_string());
    }
    async fn get_r_lock(&self, ctx: &Ctx, timeout: &DynamicTimeout) -> Result<LockContext> {
        unreachable!("the bootstrap takes no read lock")
    }
    fn r_unlock(&self, lk_ctx: LockContext) {
        unreachable!("the bootstrap takes no read lock")
    }
}

/// An object layer that hands out the namespace lock and makes buckets, or fails to as the test says.
pub(super) struct StubObjects {
    pub(super) locker: Arc<StubLocker>,
    pub(super) calls: Mutex<Vec<String>>,
    /// The error the next `make_bucket` fails with (a bucket that exists fails with `BucketExists`).
    pub(super) make_bucket_error: Mutex<Option<Error>>,
}

impl StubObjects {
    pub(super) fn new(locker: StubLocker) -> StubObjects {
        StubObjects { locker: Arc::new(locker), calls: Mutex::new(Vec::new()), make_bucket_error: Mutex::new(None) }
    }
}

#[async_trait]
impl ObjectLayer for StubObjects {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn sys_dirs(&self) -> &s3lite_kernel::domain::kernel::sysdirs::SysDirs {
        static SYS: std::sync::OnceLock<s3lite_kernel::domain::kernel::sysdirs::SysDirs> = std::sync::OnceLock::new();
        SYS.get_or_init(|| s3lite_kernel::domain::kernel::sysdirs::SysDirs::new(".s3lite.sys").unwrap())
    }
    fn new_ns_lock(&self, bucket: &str, objects: &[&str]) -> Arc<dyn RWLocker> {
        self.calls.lock().unwrap().push(format!("new_ns_lock {bucket} {}", objects.join(",")));
        self.locker.clone()
    }
    async fn make_bucket(&self, ctx: &Ctx, bucket: &str, options: MakeBucketOptions) -> Result<()> {
        self.calls.lock().unwrap().push(format!("make_bucket {bucket} lock={} versioning={}", options.lock_enabled, options.versioning_enabled));
        match self.make_bucket_error.lock().unwrap().take() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
    fn new_object_ns_lock(&self, bucket: &str, object: &str) -> Arc<dyn RWLocker> {
        unreachable!("the bootstrap does not call new_object_ns_lock")
    }
    async fn lock_objects(
        &self, ctx: &Ctx, reqs: &[ObjectLockRequest], ) -> Result<(LockContext, Box<dyn FnOnce() + Send>)> {
        unreachable!("the bootstrap does not call lock_objects")
    }
    async fn prepare_copy_object(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<CopyObjectPlan> {
        unreachable!("the bootstrap does not call prepare_copy_object")
    }
    async fn shutdown(&self, ctx: &Ctx) -> Result<()> {
        unreachable!("the bootstrap does not call shutdown")
    }
    async fn ns_scanner(
        &self, ctx: &Ctx, updates: tokio::sync::mpsc::Sender<DataUsageInfo>, want_cycle: u32, scan_mode: admin_types::HealScanMode, ) -> Result<()> {
        unreachable!("the bootstrap does not call ns_scanner")
    }
    fn backend_info(&self) -> admin_types::BackendInfo {
        unreachable!("the bootstrap does not call backend_info")
    }
    fn legacy(&self) -> bool {
        unreachable!("the bootstrap does not call legacy")
    }
    async fn storage_info(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        unreachable!("the bootstrap does not call storage_info")
    }
    async fn local_storage_info(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        unreachable!("the bootstrap does not call local_storage_info")
    }
    async fn get_bucket_info(&self, ctx: &Ctx, bucket: &str, options: BucketOptions) -> Result<BucketInfo> {
        unreachable!("the bootstrap does not call get_bucket_info")
    }
    async fn list_buckets(&self, ctx: &Ctx, options: BucketOptions) -> Result<Vec<BucketInfo>> {
        unreachable!("the bootstrap does not call list_buckets")
    }
    async fn delete_bucket(&self, ctx: &Ctx, bucket: &str, options: DeleteBucketOptions) -> Result<()> {
        unreachable!("the bootstrap does not call delete_bucket")
    }
    async fn list_objects(&self, ctx: &Ctx, args: ListObjectsArgs<'_>) -> Result<ListObjectsInfo> {
        unreachable!("the bootstrap does not call list_objects")
    }
    async fn list_objects_v2(&self, ctx: &Ctx, args: ListObjectsV2Args<'_>) -> Result<ListObjectsV2Info> {
        unreachable!("the bootstrap does not call list_objects_v2")
    }
    async fn list_object_versions(&self, ctx: &Ctx, args: ListVersionsArgs<'_>) -> Result<ListObjectVersionsInfo> {
        unreachable!("the bootstrap does not call list_object_versions")
    }
    async fn walk(
        &self, ctx: &Ctx, scope: BucketPrefix<'_>, results: tokio::sync::mpsc::Sender<ItemOrErr<ObjectInfo>>, options: WalkOptions, ) -> Result<()> {
        unreachable!("the bootstrap does not call walk")
    }
    async fn get_object_n_info(
        &self, ctx: &Ctx, object: ObjectRef<'_>, request: ReadRequest, options: ObjectOptions, ) -> Result<GetObjectReader> {
        unreachable!("the bootstrap does not call get_object_n_info")
    }
    async fn get_object_info(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        unreachable!("the bootstrap does not call get_object_info")
    }
    async fn put_object(
        &self, ctx: &Ctx, object: ObjectRef<'_>, data: PutObjReader, options: ObjectOptions, ) -> Result<ObjectInfo> {
        unreachable!("the bootstrap does not call put_object")
    }
    async fn copy_object(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<ObjectInfo> {
        unreachable!("the bootstrap does not call copy_object")
    }
    async fn delete_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        unreachable!("the bootstrap does not call delete_object")
    }
    async fn delete_objects(
        &self, ctx: &Ctx, bucket: &str, objects: Vec<ObjectToDelete>, options: ObjectOptions, ) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        unreachable!("the bootstrap does not call delete_objects")
    }
    async fn transition_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<()> {
        unreachable!("the bootstrap does not call transition_object")
    }
    async fn restore_transitioned_object(
        &self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions, ) -> Result<()> {
        unreachable!("the bootstrap does not call restore_transitioned_object")
    }
    async fn restore_request(
        &self, ctx: &Ctx, object: ObjectRef<'_>, options: ObjectOptions, target: ObjectInfo, ) -> Result<RestoreRequestStatus> {
        unreachable!("the bootstrap does not call restore_request")
    }
    async fn list_multipart_uploads(&self, ctx: &Ctx, args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo> {
        unreachable!("the bootstrap does not call list_multipart_uploads")
    }
    async fn new_multipart_upload(
        &self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions, ) -> Result<NewMultipartUploadResult> {
        unreachable!("the bootstrap does not call new_multipart_upload")
    }
    async fn copy_object_part(&self, ctx: &Ctx, spec: CopyPartSpec<'_>) -> Result<PartInfo> {
        unreachable!("the bootstrap does not call copy_object_part")
    }
    async fn put_object_part(
        &self, ctx: &Ctx, part: PartRef<'_>, data: PutObjReader, options: ObjectOptions, ) -> Result<PartInfo> {
        unreachable!("the bootstrap does not call put_object_part")
    }
    async fn get_multipart_info(
        &self, ctx: &Ctx, upload: UploadRef<'_>, options: ObjectOptions, ) -> Result<MultipartInfo> {
        unreachable!("the bootstrap does not call get_multipart_info")
    }
    async fn list_object_parts(
        &self, ctx: &Ctx, upload: UploadRef<'_>, page: PartsPage, options: ObjectOptions, ) -> Result<ListPartsInfo> {
        unreachable!("the bootstrap does not call list_object_parts")
    }
    async fn abort_multipart_upload(&self, ctx: &Ctx, upload: UploadRef<'_>, options: ObjectOptions) -> Result<()> {
        unreachable!("the bootstrap does not call abort_multipart_upload")
    }
    async fn complete_multipart_upload(
        &self, ctx: &Ctx, upload: UploadRef<'_>, uploaded_parts: Vec<CompletePart>, options: ObjectOptions, ) -> Result<ObjectInfo> {
        unreachable!("the bootstrap does not call complete_multipart_upload")
    }
    fn get_disks(&self, pool_idx: i32, set_idx: i32) -> Result<Vec<Arc<dyn StorageAPI>>> {
        unreachable!("the bootstrap does not call get_disks")
    }
    fn set_drive_counts(&self) -> Vec<i32> {
        unreachable!("the bootstrap does not call set_drive_counts")
    }
    async fn heal_format(&self, ctx: &Ctx, dry_run: bool) -> Result<admin_types::HealResultItem> {
        unreachable!("the bootstrap does not call heal_format")
    }
    async fn heal_bucket(&self, ctx: &Ctx, bucket: &str, options: admin_types::HealOpts) -> Result<admin_types::HealResultItem> {
        unreachable!("the bootstrap does not call heal_bucket")
    }
    async fn heal_object(
        &self, ctx: &Ctx, object: ObjectRef<'_>, version_id: &str, options: admin_types::HealOpts, ) -> (admin_types::HealResultItem, Option<Error>) {
        unreachable!("the bootstrap does not call heal_object")
    }
    async fn heal_objects(
        &self, ctx: &Ctx, scope: BucketPrefix<'_>, options: admin_types::HealOpts, f: HealObjectFn, ) -> Result<()> {
        unreachable!("the bootstrap does not call heal_objects")
    }
    async fn check_abandoned_parts(
        &self, ctx: &Ctx, bucket: &str, object: &str, options: admin_types::HealOpts, ) -> Result<()> {
        unreachable!("the bootstrap does not call check_abandoned_parts")
    }
    async fn health(&self, ctx: &Ctx, options: HealthOptions) -> HealthResult {
        unreachable!("the bootstrap does not call health")
    }
    async fn put_object_metadata(
        &self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions, ) -> Result<ObjectInfo> {
        unreachable!("the bootstrap does not call put_object_metadata")
    }
    async fn decom_tiered_object(
        &self, ctx: &Ctx, object: ObjectRef<'_>, file_info: FileInfo, options: ObjectOptions, ) -> Result<()> {
        unreachable!("the bootstrap does not call decom_tiered_object")
    }
    async fn put_object_tags(
        &self, ctx: &Ctx, object: ObjectRef<'_>, tags: &str, options: ObjectOptions, ) -> Result<ObjectInfo> {
        unreachable!("the bootstrap does not call put_object_tags")
    }
    async fn get_object_tags(
        &self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions, ) -> Result<Option<tags::Tags>> {
        unreachable!("the bootstrap does not call get_object_tags")
    }
    async fn delete_object_tags(
        &self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions, ) -> Result<ObjectInfo> {
        unreachable!("the bootstrap does not call delete_object_tags")
    }
}

/// An identity store with the access keys it was given; the service accounts made through it are recorded.
#[derive(Default)]
pub(super) struct StubIdentities {
    pub(super) keys: Mutex<HashMap<String, UserIdentity>>,
    /// The lookup fails (the refresh from storage failed and the key is not cached).
    pub(super) lookup_error: bool,
    /// The creation of a service account fails.
    pub(super) create_error: bool,
    /// The access keys looked up and the service accounts created: (parent, options).
    pub(super) lookups: Mutex<Vec<String>>,
    pub(super) created: Mutex<Vec<(String, NewServiceAccountOpts)>>,
}

#[async_trait]
impl CredentialLookup for StubIdentities {
    async fn check_key(&self, ctx: &Ctx, access_key: &str) -> Result<(UserIdentity, bool)> {
        self.lookups.lock().unwrap().push(access_key.to_string());
        if self.lookup_error {
            return Err(anyhow!("iam is not initialized"));
        }
        Ok(match self.keys.lock().unwrap().get(access_key) {
            Some(user) => (user.clone(), user.credentials.is_valid()),
            None => (UserIdentity::default(), false),
        })
    }
    async fn get_user(&self, ctx: &Ctx, access_key: &str) -> (UserIdentity, bool) {
        unreachable!("the bootstrap looks a key up with check_key")
    }
    fn identity_record(&self, access_key: &str) -> Result<(UserIdentity, bool)> {
        unreachable!("the bootstrap looks a key up with check_key")
    }
    fn is_temp_user(&self, name: &str) -> Result<(bool, String)> {
        unreachable!("the bootstrap looks a key up with check_key")
    }
    fn is_service_account(&self, name: &str) -> Result<(bool, String)> {
        unreachable!("the bootstrap looks a key up with check_key")
    }
}

#[async_trait]
impl ServiceAccountAdministration for StubIdentities {
    async fn new_service_account(&self, ctx: &Ctx, parent_user: &str, groups: Vec<String>, options: NewServiceAccountOpts) -> Result<(auth::Credentials, Timestamp)> {
        if self.create_error {
            return Err(anyhow!("the identity store is read only"));
        }
        self.created.lock().unwrap().push((parent_user.to_string(), options));
        Ok((auth::Credentials::default(), Timestamp::now()))
    }
    async fn update_service_account(&self, ctx: &Ctx, access_key: &str, options: UpdateServiceAccountOpts) -> Result<Timestamp> {
        unreachable!("the bootstrap only creates service accounts")
    }
    async fn delete_service_account(&self, ctx: &Ctx, access_key: &str, notify_peers: bool) -> Result<()> {
        unreachable!("the bootstrap only creates service accounts")
    }
    async fn get_service_account(&self, ctx: &Ctx, access_key: &str) -> Result<(auth::Credentials, Option<policy::Policy>)> {
        unreachable!("the bootstrap only creates service accounts")
    }
    async fn list_service_accounts(&self, ctx: &Ctx, access_key: &str) -> Result<Vec<auth::Credentials>> {
        unreachable!("the bootstrap only creates service accounts")
    }
}
