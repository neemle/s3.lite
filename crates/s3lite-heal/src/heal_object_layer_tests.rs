use anyhow::{Error, Result};
use async_trait::async_trait;
use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::miscutil::ItemOrErr;
use s3lite_ports::cmd::engine_vocab::RestoreRequestStatus;
use s3lite_ports::cmd::object_api_interface::{
    BucketOptions, DeleteBucketOptions, MakeBucketOptions, ObjectOptions, WalkOptions,
};
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ports::ports::object::BucketPrefix;
use s3lite_ports::ports::object::CopyPartSpec;
use s3lite_ports::ports::object::CopySpec;
use s3lite_ports::ports::object::ListObjectsArgs;
use s3lite_ports::ports::object::ListObjectsV2Args;
use s3lite_ports::ports::object::ListUploadsArgs;
use s3lite_ports::ports::object::ListVersionsArgs;
use s3lite_ports::ports::object::ObjectRef;
use s3lite_ports::ports::object::PartRef;
use s3lite_ports::ports::object::PartsPage;
use s3lite_ports::ports::object::ReadRequest;
use s3lite_ports::ports::object::UploadRef;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_s3client::pkg::tags;
use s3lite_types::cmd::{
    BucketInfo, CompletePart, DataUsageInfo, FileInfo, ListMultipartsInfo, ListObjectVersionsInfo, ListObjectsInfo,
    ListObjectsV2Info, ListPartsInfo, MultipartInfo, NewMultipartUploadResult, ObjectInfo, PartInfo, StorageInfo,
};
use s3lite_types::reloc::erasure::{CopyObjectPlan, HealObjectFn, HealthOptions, HealthResult, ObjectLockRequest};
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete};
use std::sync::Arc;

use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_types::{cmd::StorageError, domain::types::ErasureError};
use std::sync::Mutex;
use tokio::sync::Notify;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum HealCall {
    Format(bool),
    Bucket(String),
    Object(String, String, String),
    Walk(String, String, bool),
    ListBuckets,
}

#[derive(Default)]
pub(super) enum FormatOutcome {
    #[default]
    Healthy,
    AlreadyHealed,
    Offline,
}

pub(super) struct HealObjectLayer {
    pub(super) dirs: SysDirs,
    pub(super) calls: Mutex<Vec<HealCall>>,
    pub(super) buckets: Option<Vec<BucketInfo>>,
    pub(super) format: FormatOutcome,
    pub(super) bad_bucket: Option<String>,
    pub(super) bad_object: Option<String>,
    pub(super) walk_fails: bool,
    pub(super) walk_gate: Option<Arc<Notify>>,
    pub(super) walked: Notify,
}

impl Default for HealObjectLayer {
    fn default() -> Self {
        Self {
            dirs: SysDirs::standard(),
            calls: Mutex::new(Vec::new()),
            buckets: Some(Vec::new()),
            format: FormatOutcome::default(),
            bad_bucket: None,
            bad_object: None,
            walk_fails: false,
            walk_gate: None,
            walked: Notify::new(),
        }
    }
}

#[async_trait]
impl ObjectLayer for HealObjectLayer {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn sys_dirs(&self) -> &SysDirs {
        &self.dirs
    }

    async fn list_buckets(&self, _: &Ctx, _: BucketOptions) -> Result<Vec<BucketInfo>> {
        self.calls.lock().unwrap().push(HealCall::ListBuckets);
        self.buckets.clone().ok_or_else(|| StorageError::DiskNotFound.into())
    }

    async fn heal_format(&self, _: &Ctx, dry_run: bool) -> Result<admin_types::HealResultItem> {
        self.calls.lock().unwrap().push(HealCall::Format(dry_run));
        match self.format {
            FormatOutcome::Healthy => Ok(admin_types::HealResultItem::default()),
            FormatOutcome::AlreadyHealed => Err(ErasureError::NoHealRequired.into()),
            FormatOutcome::Offline => Err(StorageError::DiskNotFound.into()),
        }
    }

    async fn heal_bucket(&self, _: &Ctx, name: &str, _: admin_types::HealOpts) -> Result<admin_types::HealResultItem> {
        self.calls.lock().unwrap().push(HealCall::Bucket(name.into()));
        if self.bad_bucket.as_deref() == Some(name) {
            return Err(StorageError::DiskAccessDenied.into());
        }
        Ok(admin_types::HealResultItem {
            bucket: name.into(),
            type_: admin_types::HEAL_ITEM_BUCKET,
            ..Default::default()
        })
    }

    async fn heal_object(
        &self,
        _: &Ctx,
        object: ObjectRef<'_>,
        version: &str,
        _: admin_types::HealOpts,
    ) -> (admin_types::HealResultItem, Option<Error>) {
        self.calls.lock().unwrap().push(HealCall::Object(
            object.bucket.into(),
            object.object.into(),
            version.into(),
        ));
        let item = admin_types::HealResultItem {
            bucket: object.bucket.into(),
            object: object.object.into(),
            type_: admin_types::HEAL_ITEM_OBJECT,
            ..Default::default()
        };
        let error = (self.bad_object.as_deref() == Some(object.object)).then(|| StorageError::FileAccessDenied.into());
        (item, error)
    }

    async fn heal_objects(
        &self,
        _: &Ctx,
        scope: BucketPrefix<'_>,
        options: admin_types::HealOpts,
        walk: HealObjectFn,
    ) -> Result<()> {
        self.calls.lock().unwrap().push(HealCall::Walk(
            scope.bucket.into(),
            scope.prefix.into(),
            options.recursive,
        ));
        self.walked.notify_one();
        if let Some(gate) = &self.walk_gate {
            gate.notified().await;
        }
        if self.walk_fails {
            return Err(StorageError::DiskAccessDenied.into());
        }
        let item = if scope.prefix.is_empty() {
            "index".into()
        } else {
            format!("{}/index", scope.prefix)
        };
        walk(scope.bucket.into(), item, String::new(), options.scan_mode).await
    }
    fn new_ns_lock(&self, _bucket: &str, _objects: &[&str]) -> Arc<dyn RWLocker> {
        panic!("unexpected heal object layer call: new_ns_lock");
    }

    fn new_object_ns_lock(&self, _bucket: &str, _object: &str) -> Arc<dyn RWLocker> {
        panic!("unexpected heal object layer call: new_object_ns_lock");
    }

    async fn lock_objects(
        &self,
        _ctx: &Ctx,
        _reqs: &[ObjectLockRequest],
    ) -> Result<(LockContext, Box<dyn FnOnce() + Send>)> {
        panic!("unexpected heal object layer call: lock_objects");
    }

    async fn prepare_copy_object(&self, _ctx: &Ctx, _spec: CopySpec<'_>) -> Result<CopyObjectPlan> {
        panic!("unexpected heal object layer call: prepare_copy_object");
    }

    async fn shutdown(&self, _ctx: &Ctx) -> Result<()> {
        panic!("unexpected heal object layer call: shutdown");
    }

    async fn ns_scanner(
        &self,
        _ctx: &Ctx,
        _updates: tokio::sync::mpsc::Sender<DataUsageInfo>,
        _want_cycle: u32,
        _scan_mode: admin_types::HealScanMode,
    ) -> Result<()> {
        panic!("unexpected heal object layer call: ns_scanner");
    }

    fn backend_info(&self) -> admin_types::BackendInfo {
        panic!("unexpected heal object layer call: backend_info");
    }

    fn legacy(&self) -> bool {
        panic!("unexpected heal object layer call: legacy");
    }

    async fn storage_info(&self, _ctx: &Ctx, _metrics: bool) -> StorageInfo {
        panic!("unexpected heal object layer call: storage_info");
    }

    async fn local_storage_info(&self, _ctx: &Ctx, _metrics: bool) -> StorageInfo {
        panic!("unexpected heal object layer call: local_storage_info");
    }

    async fn make_bucket(&self, _ctx: &Ctx, _bucket: &str, _options: MakeBucketOptions) -> Result<()> {
        panic!("unexpected heal object layer call: make_bucket");
    }

    async fn get_bucket_info(&self, _ctx: &Ctx, _bucket: &str, _options: BucketOptions) -> Result<BucketInfo> {
        panic!("unexpected heal object layer call: get_bucket_info");
    }

    async fn delete_bucket(&self, _ctx: &Ctx, _bucket: &str, _options: DeleteBucketOptions) -> Result<()> {
        panic!("unexpected heal object layer call: delete_bucket");
    }

    async fn list_objects(&self, _ctx: &Ctx, _args: ListObjectsArgs<'_>) -> Result<ListObjectsInfo> {
        panic!("unexpected heal object layer call: list_objects");
    }

    async fn list_objects_v2(&self, _ctx: &Ctx, _args: ListObjectsV2Args<'_>) -> Result<ListObjectsV2Info> {
        panic!("unexpected heal object layer call: list_objects_v2");
    }

    async fn list_object_versions(&self, _ctx: &Ctx, _args: ListVersionsArgs<'_>) -> Result<ListObjectVersionsInfo> {
        panic!("unexpected heal object layer call: list_object_versions");
    }

    async fn walk(
        &self,
        _ctx: &Ctx,
        _scope: BucketPrefix<'_>,
        _results: tokio::sync::mpsc::Sender<ItemOrErr<ObjectInfo>>,
        _options: WalkOptions,
    ) -> Result<()> {
        panic!("unexpected heal object layer call: walk");
    }

    async fn get_object_n_info(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _request: ReadRequest,
        _options: ObjectOptions,
    ) -> Result<GetObjectReader> {
        panic!("unexpected heal object layer call: get_object_n_info");
    }

    async fn get_object_info(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected heal object layer call: get_object_info");
    }

    async fn put_object(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _data: PutObjReader,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected heal object layer call: put_object");
    }

    async fn copy_object(&self, _ctx: &Ctx, _spec: CopySpec<'_>) -> Result<ObjectInfo> {
        panic!("unexpected heal object layer call: copy_object");
    }

    async fn delete_object(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected heal object layer call: delete_object");
    }

    async fn delete_objects(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _objects: Vec<ObjectToDelete>,
        _options: ObjectOptions,
    ) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        panic!("unexpected heal object layer call: delete_objects");
    }

    async fn transition_object(&self, _ctx: &Ctx, _bucket: &str, _object: &str, _options: ObjectOptions) -> Result<()> {
        panic!("unexpected heal object layer call: transition_object");
    }

    async fn restore_transitioned_object(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<()> {
        panic!("unexpected heal object layer call: restore_transitioned_object");
    }

    async fn restore_request(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _options: ObjectOptions,
        _target: ObjectInfo,
    ) -> Result<RestoreRequestStatus> {
        panic!("unexpected heal object layer call: restore_request");
    }

    async fn list_multipart_uploads(&self, _ctx: &Ctx, _args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo> {
        panic!("unexpected heal object layer call: list_multipart_uploads");
    }

    async fn new_multipart_upload(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<NewMultipartUploadResult> {
        panic!("unexpected heal object layer call: new_multipart_upload");
    }

    async fn copy_object_part(&self, _ctx: &Ctx, _spec: CopyPartSpec<'_>) -> Result<PartInfo> {
        panic!("unexpected heal object layer call: copy_object_part");
    }

    async fn put_object_part(
        &self,
        _ctx: &Ctx,
        _part: PartRef<'_>,
        _data: PutObjReader,
        _options: ObjectOptions,
    ) -> Result<PartInfo> {
        panic!("unexpected heal object layer call: put_object_part");
    }

    async fn get_multipart_info(
        &self,
        _ctx: &Ctx,
        _upload: UploadRef<'_>,
        _options: ObjectOptions,
    ) -> Result<MultipartInfo> {
        panic!("unexpected heal object layer call: get_multipart_info");
    }

    async fn list_object_parts(
        &self,
        _ctx: &Ctx,
        _upload: UploadRef<'_>,
        _page: PartsPage,
        _options: ObjectOptions,
    ) -> Result<ListPartsInfo> {
        panic!("unexpected heal object layer call: list_object_parts");
    }

    async fn abort_multipart_upload(&self, _ctx: &Ctx, _upload: UploadRef<'_>, _options: ObjectOptions) -> Result<()> {
        panic!("unexpected heal object layer call: abort_multipart_upload");
    }

    async fn complete_multipart_upload(
        &self,
        _ctx: &Ctx,
        _upload: UploadRef<'_>,
        _uploaded_parts: Vec<CompletePart>,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected heal object layer call: complete_multipart_upload");
    }

    fn get_disks(&self, _pool_idx: i32, _set_idx: i32) -> Result<Vec<Arc<dyn StorageAPI>>> {
        panic!("unexpected heal object layer call: get_disks");
    }

    fn set_drive_counts(&self) -> Vec<i32> {
        panic!("unexpected heal object layer call: set_drive_counts");
    }

    async fn check_abandoned_parts(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: admin_types::HealOpts,
    ) -> Result<()> {
        panic!("unexpected heal object layer call: check_abandoned_parts");
    }

    async fn health(&self, _ctx: &Ctx, _options: HealthOptions) -> HealthResult {
        panic!("unexpected heal object layer call: health");
    }

    async fn put_object_metadata(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected heal object layer call: put_object_metadata");
    }

    async fn decom_tiered_object(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _file_info: FileInfo,
        _options: ObjectOptions,
    ) -> Result<()> {
        panic!("unexpected heal object layer call: decom_tiered_object");
    }

    async fn put_object_tags(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _tags: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected heal object layer call: put_object_tags");
    }

    async fn get_object_tags(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<Option<tags::Tags>> {
        panic!("unexpected heal object layer call: get_object_tags");
    }

    async fn delete_object_tags(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected heal object layer call: delete_object_tags");
    }
}
