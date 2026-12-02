use crate::admin_types;
use crate::internal::hash::ReaderPtr;
use crate::prelude::{Error, Result};
use crate::s3_client::pkg::tags;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::{miscutil::ItemOrErr, sysdirs::SysDirs};
use s3lite_ports::cmd::engine_vocab::RestoreRequestStatus;
use s3lite_ports::cmd::{BucketOptions, DeleteBucketOptions, MakeBucketOptions, ObjectOptions, WalkOptions};
use s3lite_ports::ports::{locking::RWLocker, object::*, storage::StorageAPI};
use s3lite_types::cmd::*;
use s3lite_types::reloc::{
    erasure::{CopyObjectPlan, HealObjectFn, HealthOptions, HealthResult, ObjectLockRequest},
    locking::LockContext,
    readers::{GetObjectReader, PutObjReader},
    usage::{DeletedObject, ObjectToDelete},
};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::io::AsyncReadExt;

pub(in crate::site_replication) struct ConfigObjects {
    sys: SysDirs,
    pub(super) files: Mutex<HashMap<String, Vec<u8>>>,
    pub(super) fail_read: AtomicBool,
}

impl ConfigObjects {
    pub(in crate::site_replication) fn new() -> Self {
        Self {
            sys: SysDirs::new(".test-site-config.sys").unwrap(),
            files: Mutex::new(HashMap::new()),
            fail_read: AtomicBool::new(false),
        }
    }
}

#[async_trait::async_trait]
#[allow(unused_variables)]
impl ObjectLayer for ConfigObjects {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn sys_dirs(&self) -> &s3lite_kernel::domain::kernel::sysdirs::SysDirs {
        &self.sys
    }

    fn new_ns_lock(&self, bucket: &str, objects: &[&str]) -> Arc<dyn RWLocker> {
        panic!("unexpected object layer call: new_ns_lock");
    }

    fn new_object_ns_lock(&self, bucket: &str, object: &str) -> Arc<dyn RWLocker> {
        panic!("unexpected object layer call: new_object_ns_lock");
    }

    async fn lock_objects(
        &self,
        ctx: &Ctx,
        reqs: &[ObjectLockRequest],
    ) -> Result<(LockContext, Box<dyn FnOnce() + Send>)> {
        panic!("unexpected object layer call: lock_objects");
    }

    async fn prepare_copy_object(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<CopyObjectPlan> {
        panic!("unexpected object layer call: prepare_copy_object");
    }

    async fn shutdown(&self, ctx: &Ctx) -> Result<()> {
        panic!("unexpected object layer call: shutdown");
    }

    async fn ns_scanner(
        &self,
        ctx: &Ctx,
        updates: tokio::sync::mpsc::Sender<DataUsageInfo>,
        want_cycle: u32,
        scan_mode: admin_types::HealScanMode,
    ) -> Result<()> {
        panic!("unexpected object layer call: ns_scanner");
    }

    fn backend_info(&self) -> admin_types::BackendInfo {
        panic!("unexpected object layer call: backend_info");
    }

    fn legacy(&self) -> bool {
        panic!("unexpected object layer call: legacy");
    }

    async fn storage_info(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        panic!("unexpected object layer call: storage_info");
    }

    async fn local_storage_info(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        panic!("unexpected object layer call: local_storage_info");
    }

    async fn make_bucket(&self, ctx: &Ctx, bucket: &str, options: MakeBucketOptions) -> Result<()> {
        panic!("unexpected object layer call: make_bucket");
    }

    async fn get_bucket_info(&self, ctx: &Ctx, bucket: &str, options: BucketOptions) -> Result<BucketInfo> {
        panic!("unexpected object layer call: get_bucket_info");
    }

    async fn list_buckets(&self, ctx: &Ctx, options: BucketOptions) -> Result<Vec<BucketInfo>> {
        panic!("unexpected object layer call: list_buckets");
    }

    async fn delete_bucket(&self, ctx: &Ctx, bucket: &str, options: DeleteBucketOptions) -> Result<()> {
        panic!("unexpected object layer call: delete_bucket");
    }

    async fn list_objects(&self, ctx: &Ctx, args: ListObjectsArgs<'_>) -> Result<ListObjectsInfo> {
        panic!("unexpected object layer call: list_objects");
    }

    async fn list_objects_v2(&self, ctx: &Ctx, args: ListObjectsV2Args<'_>) -> Result<ListObjectsV2Info> {
        panic!("unexpected object layer call: list_objects_v2");
    }

    async fn list_object_versions(&self, ctx: &Ctx, args: ListVersionsArgs<'_>) -> Result<ListObjectVersionsInfo> {
        panic!("unexpected object layer call: list_object_versions");
    }

    async fn walk(
        &self,
        ctx: &Ctx,
        scope: BucketPrefix<'_>,
        results: tokio::sync::mpsc::Sender<ItemOrErr<ObjectInfo>>,
        options: WalkOptions,
    ) -> Result<()> {
        panic!("unexpected object layer call: walk");
    }

    async fn get_object_n_info(
        &self,
        ctx: &Ctx,
        object: ObjectRef<'_>,
        request: ReadRequest,
        options: ObjectOptions,
    ) -> Result<GetObjectReader> {
        assert_eq!(object.bucket, self.sys.meta());
        if self.fail_read.load(Ordering::SeqCst) {
            return Err(StorageError::FaultyDisk.into());
        }
        let content = self
            .files
            .lock()
            .unwrap()
            .get(object.object)
            .cloned()
            .ok_or_else(|| to_object_err(StorageError::FileNotFound.into(), &[object.bucket, object.object]))?;
        let info = ObjectInfo {
            name: object.object.into(),
            size: content.len() as i64,
            ..Default::default()
        };
        Ok(GetObjectReader {
            reader: Box::new(std::io::Cursor::new(content)),
            obj_info: info,
            clean_up_fns: Vec::new(),
            once: std::sync::Once::new(),
        })
    }

    async fn get_object_info(
        &self,
        ctx: &Ctx,
        bucket: &str,
        object: &str,
        options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected object layer call: get_object_info");
    }

    async fn put_object(
        &self,
        ctx: &Ctx,
        object: ObjectRef<'_>,
        data: PutObjReader,
        options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        assert_eq!(object.bucket, self.sys.meta());
        assert!(options.max_parity);
        let mut bytes = Vec::new();
        data.reader.clone_reader().read_to_end(&mut bytes).await?;
        self.files.lock().unwrap().insert(object.object.into(), bytes);
        Ok(ObjectInfo {
            name: object.object.into(),
            ..Default::default()
        })
    }

    async fn copy_object(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<ObjectInfo> {
        panic!("unexpected object layer call: copy_object");
    }

    async fn delete_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        assert_eq!(bucket, self.sys.meta());
        assert!(options.delete_prefix && options.delete_prefix_object);
        self.files.lock().unwrap().remove(object);
        Ok(ObjectInfo {
            name: object.into(),
            ..Default::default()
        })
    }

    async fn delete_objects(
        &self,
        ctx: &Ctx,
        bucket: &str,
        objects: Vec<ObjectToDelete>,
        options: ObjectOptions,
    ) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        panic!("unexpected object layer call: delete_objects");
    }

    async fn transition_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<()> {
        panic!("unexpected object layer call: transition_object");
    }

    async fn restore_transitioned_object(
        &self,
        ctx: &Ctx,
        bucket: &str,
        object: &str,
        options: ObjectOptions,
    ) -> Result<()> {
        panic!("unexpected object layer call: restore_transitioned_object");
    }

    async fn restore_request(
        &self,
        ctx: &Ctx,
        object: ObjectRef<'_>,
        options: ObjectOptions,
        target: ObjectInfo,
    ) -> Result<RestoreRequestStatus> {
        panic!("unexpected object layer call: restore_request");
    }

    async fn list_multipart_uploads(&self, ctx: &Ctx, args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo> {
        panic!("unexpected object layer call: list_multipart_uploads");
    }

    async fn new_multipart_upload(
        &self,
        ctx: &Ctx,
        bucket: &str,
        object: &str,
        options: ObjectOptions,
    ) -> Result<NewMultipartUploadResult> {
        panic!("unexpected object layer call: new_multipart_upload");
    }

    async fn copy_object_part(&self, ctx: &Ctx, spec: CopyPartSpec<'_>) -> Result<PartInfo> {
        panic!("unexpected object layer call: copy_object_part");
    }

    async fn put_object_part(
        &self,
        ctx: &Ctx,
        part: PartRef<'_>,
        data: PutObjReader,
        options: ObjectOptions,
    ) -> Result<PartInfo> {
        panic!("unexpected object layer call: put_object_part");
    }

    async fn get_multipart_info(
        &self,
        ctx: &Ctx,
        upload: UploadRef<'_>,
        options: ObjectOptions,
    ) -> Result<MultipartInfo> {
        panic!("unexpected object layer call: get_multipart_info");
    }

    async fn list_object_parts(
        &self,
        ctx: &Ctx,
        upload: UploadRef<'_>,
        page: PartsPage,
        options: ObjectOptions,
    ) -> Result<ListPartsInfo> {
        panic!("unexpected object layer call: list_object_parts");
    }

    async fn abort_multipart_upload(&self, ctx: &Ctx, upload: UploadRef<'_>, options: ObjectOptions) -> Result<()> {
        panic!("unexpected object layer call: abort_multipart_upload");
    }

    async fn complete_multipart_upload(
        &self,
        ctx: &Ctx,
        upload: UploadRef<'_>,
        uploaded_parts: Vec<CompletePart>,
        options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected object layer call: complete_multipart_upload");
    }

    fn get_disks(&self, pool_idx: i32, set_idx: i32) -> Result<Vec<Arc<dyn StorageAPI>>> {
        panic!("unexpected object layer call: get_disks");
    }

    fn set_drive_counts(&self) -> Vec<i32> {
        panic!("unexpected object layer call: set_drive_counts");
    }

    async fn heal_format(&self, ctx: &Ctx, dry_run: bool) -> Result<admin_types::HealResultItem> {
        panic!("unexpected object layer call: heal_format");
    }

    async fn heal_bucket(
        &self,
        ctx: &Ctx,
        bucket: &str,
        options: admin_types::HealOpts,
    ) -> Result<admin_types::HealResultItem> {
        panic!("unexpected object layer call: heal_bucket");
    }

    async fn heal_object(
        &self,
        ctx: &Ctx,
        object: ObjectRef<'_>,
        version_id: &str,
        options: admin_types::HealOpts,
    ) -> (admin_types::HealResultItem, Option<Error>) {
        panic!("unexpected object layer call: heal_object");
    }

    async fn heal_objects(
        &self,
        ctx: &Ctx,
        scope: BucketPrefix<'_>,
        options: admin_types::HealOpts,
        f: HealObjectFn,
    ) -> Result<()> {
        panic!("unexpected object layer call: heal_objects");
    }

    async fn check_abandoned_parts(
        &self,
        ctx: &Ctx,
        bucket: &str,
        object: &str,
        options: admin_types::HealOpts,
    ) -> Result<()> {
        panic!("unexpected object layer call: check_abandoned_parts");
    }

    async fn health(&self, ctx: &Ctx, options: HealthOptions) -> HealthResult {
        panic!("unexpected object layer call: health");
    }

    async fn put_object_metadata(
        &self,
        ctx: &Ctx,
        bucket: &str,
        object: &str,
        options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected object layer call: put_object_metadata");
    }

    async fn decom_tiered_object(
        &self,
        ctx: &Ctx,
        object: ObjectRef<'_>,
        file_info: FileInfo,
        options: ObjectOptions,
    ) -> Result<()> {
        panic!("unexpected object layer call: decom_tiered_object");
    }

    async fn put_object_tags(
        &self,
        ctx: &Ctx,
        object: ObjectRef<'_>,
        tags: &str,
        options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected object layer call: put_object_tags");
    }

    async fn get_object_tags(
        &self,
        ctx: &Ctx,
        bucket: &str,
        object: &str,
        options: ObjectOptions,
    ) -> Result<Option<tags::Tags>> {
        panic!("unexpected object layer call: get_object_tags");
    }

    async fn delete_object_tags(
        &self,
        ctx: &Ctx,
        bucket: &str,
        object: &str,
        options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected object layer call: delete_object_tags");
    }
}
