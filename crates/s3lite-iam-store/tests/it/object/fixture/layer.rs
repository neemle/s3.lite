//! The object layer of the records that are kept in memory.
use anyhow::{Error, Result};
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::{miscutil::ItemOrErr, sysdirs::SysDirs};
use s3lite_ports::cmd::{BucketOptions, DeleteBucketOptions, MakeBucketOptions, ObjectOptions, WalkOptions};
use s3lite_ports::cmd::engine_vocab::RestoreRequestStatus;
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ports::ports::object::{BucketPrefix, CopyPartSpec, CopySpec, ListObjectsArgs, ListObjectsV2Args, ListUploadsArgs, ListVersionsArgs, ObjectLayer, ObjectRef, PartRef, PartsPage, ReadRequest, UploadRef};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::{BucketInfo, CompletePart, DataUsageInfo, FileInfo, ListMultipartsInfo, ListObjectVersionsInfo, ListObjectsInfo, ListObjectsV2Info, ListPartsInfo, MultipartInfo, NewMultipartUploadResult, ObjectInfo, PartInfo, StorageInfo};
use s3lite_types::reloc::erasure::{CopyObjectPlan, HealObjectFn, HealthOptions, HealthResult, ObjectLockRequest};
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete};
use s3lite_time::Timestamp;
use std::io::{Cursor, Read};
use std::sync::{Arc, Once};
use s3lite_iam_store::{admin_types, s3_client::pkg::tags};
use super::{LocalLock, MemoryObjects, unused};

#[async_trait]
impl ObjectLayer for MemoryObjects {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn sys_dirs(&self) -> &SysDirs {
        &self.sys_dirs
    }

    fn new_ns_lock(&self, bucket: &str, objects: &[&str]) -> Arc<dyn RWLocker> {
        assert_eq!(bucket, self.sys_dirs.meta());
        self.locks.lock().unwrap().entry(objects.join("/")).or_default().clone()
    }

    fn new_object_ns_lock(&self, bucket: &str, object: &str) -> Arc<dyn RWLocker> {
        self.new_ns_lock(bucket, &[object])
    }

    fn legacy(&self) -> bool {
        false
    }

    async fn walk(
        &self,
        ctx: &Ctx,
        scope: BucketPrefix<'_>,
        results: tokio::sync::mpsc::Sender<ItemOrErr<ObjectInfo>>,
        _: WalkOptions,
    ) -> Result<()> {
        assert_eq!(scope.bucket, self.sys_dirs.meta());
        if let Some(error) = self.walk_failure.lock().unwrap().take() {
            return Err(error.into());
        }
        if let Some(item) = self.next_walk_item.lock().unwrap().take() {
            assert!(results.try_send(item).is_ok(), "walk must accept its first item");
            return Ok(());
        }
        let entries: Vec<_> = self.records.lock().unwrap().values()
            .filter(|(info, _)| info.name.starts_with(scope.prefix))
            .map(|(info, _)| info.clone())
            .collect();
        let ctx = ctx.clone();
        tokio::spawn(async move {
            for info in entries {
                let delivered = tokio::select! {
                    sent = results.send(ItemOrErr { item: info, err: None }) => sent.is_ok(),
                    _ = ctx.cancelled() => false,
                };
                if !delivered {
                    break;
                }
            }
        });
        Ok(())
    }

    async fn get_object_n_info(
        &self,
        ctx: &Ctx,
        object: ObjectRef<'_>,
        _: ReadRequest,
        _: ObjectOptions,
    ) -> Result<GetObjectReader> {
        if let Some(error) = ctx.err() {
            return Err(error.into());
        }
        {
            let mut failure = self.read_failure.lock().unwrap();
            if failure.as_ref().is_some_and(|(name, _, _)| name == object.object) {
                let (name, error, skips) = failure.take().unwrap();
                if skips == 0 {
                    return Err(error.into());
                }
                *failure = Some((name, error, skips - 1));
            }
        }
        let (obj_info, data) = self.document(object.bucket, object.object)?;
        Ok(GetObjectReader {
            reader: Box::new(Cursor::new(data)),
            obj_info,
            clean_up_fns: Vec::new(),
            once: Once::new(),
        })
    }

    async fn get_object_info(&self, _: &Ctx, bucket: &str, object: &str, _: ObjectOptions) -> Result<ObjectInfo> {
        self.document(bucket, object).map(|(info, _)| info)
    }

    async fn put_object(
        &self, ctx: &Ctx, object: ObjectRef<'_>, data: PutObjReader, options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        assert_eq!(object.bucket, self.sys_dirs.meta());
        assert!(options.max_parity);
        if let Some(error) = ctx.err() {
            return Err(error.into());
        }
        {
            let mut failure = self.write_failure.lock().unwrap();
            if failure.as_ref().is_some_and(|(name, _)| name == object.object) {
                return Err(failure.take().unwrap().1.into());
            }
        }
        let mut bytes = Vec::new();
        let mut reader = data.reader.as_ref().unwrap().as_ref();
        reader.read_to_end(&mut bytes)?;
        Ok(self.insert(object.object, bytes, Timestamp::now()))
    }

    async fn delete_object(&self, _: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        assert_eq!(bucket, self.sys_dirs.meta());
        assert!(options.delete_prefix && options.delete_prefix_object);
        let mut failure = self.delete_failure.lock().unwrap();
        if failure.as_ref().is_some_and(|(name, _)| name == object) {
            return Err(failure.take().unwrap().1.into());
        }
        Ok(self.records.lock().unwrap().remove(object).map(|(info, _)| info).unwrap_or_default())
    }

    async fn lock_objects(&self, _ctx: &Ctx, _reqs: &[ObjectLockRequest]) -> Result<(LockContext, Box<dyn FnOnce() + Send>)> { unused() }

    async fn prepare_copy_object(&self, _ctx: &Ctx, _spec: CopySpec<'_>) -> Result<CopyObjectPlan> { unused() }

    async fn shutdown(&self, _ctx: &Ctx) -> Result<()> { unused() }

    async fn ns_scanner(&self, _ctx: &Ctx, _updates: tokio::sync::mpsc::Sender<DataUsageInfo>, _want_cycle: u32, _scan_mode: admin_types::HealScanMode) -> Result<()> { unused() }

    fn backend_info(&self) -> admin_types::BackendInfo { unused() }

    async fn storage_info(&self, _ctx: &Ctx, _metrics: bool) -> StorageInfo { unused() }

    async fn local_storage_info(&self, _ctx: &Ctx, _metrics: bool) -> StorageInfo { unused() }

    async fn make_bucket(&self, _ctx: &Ctx, _bucket: &str, _options: MakeBucketOptions) -> Result<()> { unused() }

    async fn get_bucket_info(&self, _ctx: &Ctx, _bucket: &str, _options: BucketOptions) -> Result<BucketInfo> { unused() }

    async fn list_buckets(&self, _ctx: &Ctx, _options: BucketOptions) -> Result<Vec<BucketInfo>> { unused() }

    async fn delete_bucket(&self, _ctx: &Ctx, _bucket: &str, _options: DeleteBucketOptions) -> Result<()> { unused() }

    async fn list_objects(&self, _ctx: &Ctx, _args: ListObjectsArgs<'_>) -> Result<ListObjectsInfo> { unused() }

    async fn list_objects_v2(&self, _ctx: &Ctx, _args: ListObjectsV2Args<'_>) -> Result<ListObjectsV2Info> { unused() }

    async fn list_object_versions(&self, _ctx: &Ctx, _args: ListVersionsArgs<'_>) -> Result<ListObjectVersionsInfo> { unused() }

    async fn copy_object(&self, _ctx: &Ctx, _spec: CopySpec<'_>) -> Result<ObjectInfo> { unused() }

    async fn delete_objects(&self, _ctx: &Ctx, _bucket: &str, _objects: Vec<ObjectToDelete>, _options: ObjectOptions) -> (Vec<DeletedObject>, Vec<Option<Error>>) { unused() }

    async fn transition_object(&self, _ctx: &Ctx, _bucket: &str, _object: &str, _options: ObjectOptions) -> Result<()> { unused() }

    async fn restore_transitioned_object(&self, _ctx: &Ctx, _bucket: &str, _object: &str, _options: ObjectOptions) -> Result<()> { unused() }

    async fn restore_request(&self, _ctx: &Ctx, _object: ObjectRef<'_>, _options: ObjectOptions, _target: ObjectInfo) -> Result<RestoreRequestStatus> { unused() }

    async fn list_multipart_uploads(&self, _ctx: &Ctx, _args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo> { unused() }

    async fn new_multipart_upload(&self, _ctx: &Ctx, _bucket: &str, _object: &str, _options: ObjectOptions) -> Result<NewMultipartUploadResult> { unused() }

    async fn copy_object_part(&self, _ctx: &Ctx, _spec: CopyPartSpec<'_>) -> Result<PartInfo> { unused() }

    async fn put_object_part(&self, _ctx: &Ctx, _part: PartRef<'_>, _data: PutObjReader, _options: ObjectOptions) -> Result<PartInfo> { unused() }

    async fn get_multipart_info(&self, _ctx: &Ctx, _upload: UploadRef<'_>, _options: ObjectOptions) -> Result<MultipartInfo> { unused() }

    async fn list_object_parts(&self, _ctx: &Ctx, _upload: UploadRef<'_>, _page: PartsPage, _options: ObjectOptions) -> Result<ListPartsInfo> { unused() }

    async fn abort_multipart_upload(&self, _ctx: &Ctx, _upload: UploadRef<'_>, _options: ObjectOptions) -> Result<()> { unused() }

    async fn complete_multipart_upload(&self, _ctx: &Ctx, _upload: UploadRef<'_>, _uploaded_parts: Vec<CompletePart>, _options: ObjectOptions) -> Result<ObjectInfo> { unused() }

    fn get_disks(&self, _pool_idx: i32, _set_idx: i32) -> Result<Vec<Arc<dyn StorageAPI>>> { unused() }

    fn set_drive_counts(&self) -> Vec<i32> { unused() }

    async fn heal_format(&self, _ctx: &Ctx, _dry_run: bool) -> Result<admin_types::HealResultItem> { unused() }

    async fn heal_bucket(&self, _ctx: &Ctx, _bucket: &str, _options: admin_types::HealOpts) -> Result<admin_types::HealResultItem> { unused() }

    async fn heal_object(&self, _ctx: &Ctx, _object: ObjectRef<'_>, _version_id: &str, _options: admin_types::HealOpts) -> (admin_types::HealResultItem, Option<Error>) { unused() }

    async fn heal_objects(&self, _ctx: &Ctx, _scope: BucketPrefix<'_>, _options: admin_types::HealOpts, _f: HealObjectFn) -> Result<()> { unused() }

    async fn check_abandoned_parts(&self, _ctx: &Ctx, _bucket: &str, _object: &str, _options: admin_types::HealOpts) -> Result<()> { unused() }

    async fn health(&self, _ctx: &Ctx, _options: HealthOptions) -> HealthResult { unused() }

    async fn put_object_metadata(&self, _ctx: &Ctx, _bucket: &str, _object: &str, _options: ObjectOptions) -> Result<ObjectInfo> { unused() }

    async fn decom_tiered_object(&self, _ctx: &Ctx, _object: ObjectRef<'_>, _file_info: FileInfo, _options: ObjectOptions) -> Result<()> { unused() }

    async fn put_object_tags(&self, _ctx: &Ctx, _object: ObjectRef<'_>, _tags: &str, _options: ObjectOptions) -> Result<ObjectInfo> { unused() }

    async fn get_object_tags(&self, _ctx: &Ctx, _bucket: &str, _object: &str, _options: ObjectOptions) -> Result<Option<tags::Tags>> { unused() }

    async fn delete_object_tags(&self, _ctx: &Ctx, _bucket: &str, _object: &str, _options: ObjectOptions) -> Result<ObjectInfo> { unused() }
}
