use anyhow::{Error, Result};
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::{miscutil::ItemOrErr, sysdirs::SysDirs};
use s3lite_ports::cmd::{BucketOptions, DeleteBucketOptions, MakeBucketOptions, ObjectOptions, WalkOptions};
use s3lite_ports::cmd::engine_vocab::RestoreRequestStatus;
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ports::ports::object::{
    BucketPrefix, CopyPartSpec, CopySpec, ListObjectsArgs, ListObjectsV2Args, ListUploadsArgs,
    ListVersionsArgs, ObjectLayer, ObjectRef, PartRef, PartsPage, ReadRequest, UploadRef,
};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::{
    BucketInfo, CompletePart, DataUsageInfo, FileInfo, ListMultipartsInfo,
    ListObjectVersionsInfo, ListObjectsInfo, ListObjectsV2Info, ListPartsInfo, MultipartInfo,
    NewMultipartUploadResult, ObjectInfo, ObjectNotFound, PartInfo, StorageError, StorageInfo,
};
use s3lite_types::reloc::erasure::{CopyObjectPlan, HealObjectFn, HealthOptions, HealthResult, ObjectLockRequest};
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete};
use crate::admin_types;
use crate::s3_client::pkg::tags;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Once};
use std::time::SystemTime;
use std::io::Read;

pub(super) struct ConfigObjects {
    sys: SysDirs,
    files: Mutex<BTreeMap<String, (ObjectInfo, Vec<u8>)>>,
    pub(super) read_failure: Option<StorageError>,
    pub(super) write_failure: Option<StorageError>,
    pub(super) delete_failure: Option<StorageError>,
}

impl Default for ConfigObjects {
    fn default() -> Self {
        Self {
            sys: SysDirs::standard(),
            files: Mutex::new(BTreeMap::new()),
            read_failure: None,
            write_failure: None,
            delete_failure: None,
        }
    }
}

impl ConfigObjects {
    /// An empty store whose system volume is `sys`.
    pub(super) fn on_volume(sys: SysDirs) -> Self {
        Self { sys, ..Self::default() }
    }

    pub(super) fn insert(&self, name: &str, data: Vec<u8>, modified: SystemTime) -> ObjectInfo {
        let info = ObjectInfo {
            bucket: self.sys.meta().into(),
            name: name.into(),
            mod_time: modified.into(),
            size: data.len() as i64,
            ..Default::default()
        };
        self.files.lock().unwrap().insert(name.into(), (info.clone(), data));
        info
    }

    pub(super) fn bytes(&self, name: &str) -> Option<Vec<u8>> {
        self.files.lock().unwrap().get(name).map(|(_, bytes)| bytes.clone())
    }
}

#[async_trait]
impl ObjectLayer for ConfigObjects {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn sys_dirs(&self) -> &s3lite_kernel::domain::kernel::sysdirs::SysDirs {
        &self.sys
    }

    fn new_ns_lock(&self, _bucket: &str, _objects: &[&str]) -> Arc<dyn RWLocker> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    fn new_object_ns_lock(&self, _bucket: &str, _object: &str) -> Arc<dyn RWLocker> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn lock_objects(
        &self,
        _ctx: &Ctx,
        _reqs: &[ObjectLockRequest],
    ) -> Result<(LockContext, Box<dyn FnOnce() + Send>)> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn prepare_copy_object(&self, _ctx: &Ctx, _spec: CopySpec<'_>) -> Result<CopyObjectPlan> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn shutdown(&self, _ctx: &Ctx) -> Result<()> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn ns_scanner(
        &self,
        _ctx: &Ctx,
        _updates: tokio::sync::mpsc::Sender<DataUsageInfo>,
        _want_cycle: u32,
        _scan_mode: admin_types::HealScanMode,
    ) -> Result<()> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    fn backend_info(&self) -> admin_types::BackendInfo {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    fn legacy(&self) -> bool {
        false
    }

    async fn storage_info(&self, _ctx: &Ctx, _metrics: bool) -> StorageInfo {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn local_storage_info(&self, _ctx: &Ctx, _metrics: bool) -> StorageInfo {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn make_bucket(&self, _ctx: &Ctx, _bucket: &str, _options: MakeBucketOptions) -> Result<()> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn get_bucket_info(&self, _ctx: &Ctx, _bucket: &str, _options: BucketOptions) -> Result<BucketInfo> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn list_buckets(&self, _ctx: &Ctx, _options: BucketOptions) -> Result<Vec<BucketInfo>> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn delete_bucket(&self, _ctx: &Ctx, _bucket: &str, _options: DeleteBucketOptions) -> Result<()> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn list_objects(&self, ctx: &Ctx, args: ListObjectsArgs<'_>) -> Result<ListObjectsInfo> {
        assert_eq!(args.bucket, self.sys.meta());
        if let Some(error) = ctx.err() {
            return Err(error.into());
        }
        let files = self.files.lock().unwrap();
        let mut page = files.iter().filter(|(name, _)| {
            name.starts_with(args.prefix) && name.as_str() > args.marker
        });
        let Some((name, (metadata, _))) = page.next() else {
            return Ok(ListObjectsInfo::default());
        };
        let is_truncated = page.next().is_some();
        Ok(ListObjectsInfo {
            is_truncated,
            next_marker: if is_truncated { name.clone() } else { String::new() },
            objects: vec![metadata.clone()],
            ..Default::default()
        })
    }

    async fn list_objects_v2(&self, _ctx: &Ctx, _args: ListObjectsV2Args<'_>) -> Result<ListObjectsV2Info> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn list_object_versions(&self, _ctx: &Ctx, _args: ListVersionsArgs<'_>) -> Result<ListObjectVersionsInfo> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn walk(
        &self,
        _ctx: &Ctx,
        _scope: BucketPrefix<'_>,
        _results: tokio::sync::mpsc::Sender<ItemOrErr<ObjectInfo>>,
        _options: WalkOptions,
    ) -> Result<()> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn get_object_n_info(
        &self,
        _ctx: &Ctx,
        object: ObjectRef<'_>,
        _request: ReadRequest,
        _options: ObjectOptions,
    ) -> Result<GetObjectReader> {
        assert_eq!(object.bucket, self.sys.meta());
        if let Some(error) = self.read_failure {
            return Err(error.into());
        }
        let (info, bytes) = self.files.lock().unwrap().get(object.object).cloned().ok_or_else(|| {
            ObjectNotFound { bucket: object.bucket.into(), object: object.object.into(), ..Default::default() }
        })?;
        Ok(GetObjectReader {
            reader: Box::new(std::io::Cursor::new(bytes)),
            obj_info: info,
            clean_up_fns: Vec::new(),
            once: Once::new(),
        })
    }

    async fn get_object_info(&self, _ctx: &Ctx, _bucket: &str, _object: &str, _options: ObjectOptions)
        -> Result<ObjectInfo> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn put_object(
        &self,
        _ctx: &Ctx,
        object: ObjectRef<'_>,
        data: PutObjReader,
        options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        assert_eq!(object.bucket, self.sys.meta());
        assert!(options.max_parity);
        if let Some(error) = self.write_failure {
            return Err(error.into());
        }
        let mut bytes = Vec::new();
        let mut source = data.reader.as_ref().unwrap().as_ref();
        source.read_to_end(&mut bytes)?;
        Ok(self.insert(object.object, bytes, std::time::UNIX_EPOCH))
    }

    async fn copy_object(&self, _ctx: &Ctx, _spec: CopySpec<'_>) -> Result<ObjectInfo> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn delete_object(&self, _ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        assert_eq!(bucket, self.sys.meta());
        assert!(options.delete_prefix && options.delete_prefix_object);
        if let Some(error) = self.delete_failure {
            return Err(error.into());
        }
        let removed = self.files.lock().unwrap().remove(object);
        Ok(removed.map_or_else(ObjectInfo::default, |(metadata, _)| metadata))
    }

    async fn delete_objects(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _objects: Vec<ObjectToDelete>,
        _options: ObjectOptions,
    ) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn transition_object(&self, _ctx: &Ctx, _bucket: &str, _object: &str, _options: ObjectOptions) -> Result<()> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn restore_transitioned_object(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<()> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn restore_request(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _options: ObjectOptions,
        _target: ObjectInfo,
    ) -> Result<RestoreRequestStatus> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn list_multipart_uploads(&self, _ctx: &Ctx, _args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn new_multipart_upload(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<NewMultipartUploadResult> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn copy_object_part(&self, _ctx: &Ctx, _spec: CopyPartSpec<'_>) -> Result<PartInfo> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn put_object_part(
        &self,
        _ctx: &Ctx,
        _part: PartRef<'_>,
        _data: PutObjReader,
        _options: ObjectOptions,
    ) -> Result<PartInfo> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn get_multipart_info(
        &self,
        _ctx: &Ctx,
        _upload: UploadRef<'_>,
        _options: ObjectOptions,
    ) -> Result<MultipartInfo> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn list_object_parts(
        &self,
        _ctx: &Ctx,
        _upload: UploadRef<'_>,
        _page: PartsPage,
        _options: ObjectOptions,
    ) -> Result<ListPartsInfo> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn abort_multipart_upload(&self, _ctx: &Ctx, _upload: UploadRef<'_>, _options: ObjectOptions) -> Result<()> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn complete_multipart_upload(
        &self,
        _ctx: &Ctx,
        _upload: UploadRef<'_>,
        _uploaded_parts: Vec<CompletePart>,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    fn get_disks(&self, _pool_idx: i32, _set_idx: i32) -> Result<Vec<Arc<dyn StorageAPI>>> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    fn set_drive_counts(&self) -> Vec<i32> {
        vec![4, 8]
    }

    async fn heal_format(&self, _ctx: &Ctx, _dry_run: bool) -> Result<admin_types::HealResultItem> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn heal_bucket(&self, _ctx: &Ctx, _bucket: &str, _options: admin_types::HealOpts) -> Result<admin_types::HealResultItem> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn heal_object(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _version_id: &str,
        _options: admin_types::HealOpts,
    ) -> (admin_types::HealResultItem, Option<Error>) {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn heal_objects(
        &self,
        _ctx: &Ctx,
        _scope: BucketPrefix<'_>,
        _options: admin_types::HealOpts,
        _f: HealObjectFn,
    ) -> Result<()> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn check_abandoned_parts(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: admin_types::HealOpts,
    ) -> Result<()> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn health(&self, _ctx: &Ctx, _options: HealthOptions) -> HealthResult {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn put_object_metadata(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn decom_tiered_object(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _file_info: FileInfo,
        _options: ObjectOptions,
    ) -> Result<()> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn put_object_tags(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _tags: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn get_object_tags(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<Option<tags::Tags>> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }

    async fn delete_object_tags(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        unreachable!("unexpected object-layer operation in a configuration unit test")
    }
}
