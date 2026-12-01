use crate::admin_types;
use crate::cmd::engine_vocab::RestoreRequestStatus;
use crate::cmd::object_api_interface::{
    BucketOptions, DeleteBucketOptions, MakeBucketOptions, ObjectOptions, WalkOptions,
};
use crate::ports::locking::RWLocker;
use crate::ports::object::BucketPrefix;
use crate::ports::object::CopyPartSpec;
use crate::ports::object::CopySpec;
use crate::ports::object::ListObjectsArgs;
use crate::ports::object::ListObjectsV2Args;
use crate::ports::object::ListUploadsArgs;
use crate::ports::object::ListVersionsArgs;
use crate::ports::object::ObjectLayer;
use crate::ports::object::ObjectRef;
use crate::ports::object::PartRef;
use crate::ports::object::PartsPage;
use crate::ports::object::ReadRequest;
use crate::ports::object::UploadRef;
use crate::ports::storage::StorageAPI;
use crate::prelude::{Error, Result};
use crate::s3_client::pkg::tags;
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::miscutil::ItemOrErr;
use s3lite_types::cmd::{
    BucketInfo, CompletePart, DataUsageInfo, FileInfo, ListMultipartsInfo, ListObjectVersionsInfo, ListObjectsInfo,
    ListObjectsV2Info, ListPartsInfo, MultipartInfo, NewMultipartUploadResult, ObjectInfo, PartInfo, StorageInfo,
};
use s3lite_types::reloc::erasure::{CopyObjectPlan, HealObjectFn, HealthOptions, HealthResult, ObjectLockRequest};
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete};
use std::sync::Arc;

use s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use std::io::Cursor;
use std::sync::atomic::{AtomicUsize, Ordering};

pub(super) const BUCKET: &str = "backups";
pub(super) const OBJECT: &str = "archive.tar";

#[derive(Clone)]
pub(super) struct RequestMarker;

pub(super) fn request_context() -> Ctx {
    Ctx::background().with_value(RequestMarker)
}

fn confirm_context(ctx: &Ctx) {
    assert!(ctx.value::<RequestMarker>().is_some(), "forwarded request context");
}

fn rejection<T>(ctx: &Ctx, operation: &'static str) -> Result<T> {
    confirm_context(ctx);
    Err(anyhow::anyhow!("object layer rejected {operation}"))
}

#[derive(Default)]
pub(super) struct SpyLock {
    pub(super) releases: AtomicUsize,
}

#[async_trait]
impl RWLocker for SpyLock {
    async fn get_lock(&self, ctx: &Ctx, _timeout: &DynamicTimeout) -> Result<LockContext> {
        rejection(ctx, "write lock")
    }
    fn unlock_exclusive(&self, _lk_ctx: LockContext) {
        self.releases.fetch_add(1, Ordering::SeqCst);
    }
    async fn get_r_lock(&self, ctx: &Ctx, _timeout: &DynamicTimeout) -> Result<LockContext> {
        rejection(ctx, "read lock")
    }
    fn r_unlock(&self, _lk_ctx: LockContext) {
        panic!("unexpected read-lock release");
    }
}

pub(super) struct SpyLayer {
    sys: SysDirs,
    lock: Arc<SpyLock>,
    pub(super) close_calls: Arc<AtomicUsize>,
    pub(super) last_headers: parking_lot::Mutex<Option<http::HeaderMap>>,
}

impl SpyLayer {
    pub(super) fn new() -> Self {
        Self {
            sys: SysDirs::new(".adapter.sys").unwrap(),
            lock: Arc::new(SpyLock::default()),
            close_calls: Arc::new(AtomicUsize::new(0)),
            last_headers: parking_lot::Mutex::new(None),
        }
    }

    fn object_reader(&self, object: &str) -> GetObjectReader {
        let reader: Box<dyn tokio::io::AsyncRead + Send + Unpin> = if object == OBJECT {
            Box::new(Cursor::new(b"archive data"))
        } else {
            let broken = Err::<bytes::Bytes, _>(std::io::Error::from(std::io::ErrorKind::ConnectionReset));
            Box::new(tokio_util::io::StreamReader::new(futures::stream::iter([broken])))
        };
        let close = self.close_calls.clone();
        GetObjectReader {
            reader,
            obj_info: ObjectInfo { name: object.into(), ..Default::default() },
            clean_up_fns: vec![Box::new(move || {
                close.fetch_add(1, Ordering::SeqCst);
            })],
            once: std::sync::Once::new(),
        }
    }
}

#[async_trait]
impl ObjectLayer for SpyLayer {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn sys_dirs(&self) -> &s3lite_kernel::domain::kernel::sysdirs::SysDirs {
        &self.sys
    }

    fn new_ns_lock(&self, bucket: &str, objects: &[&str]) -> Arc<dyn RWLocker> {
        assert_eq!((bucket, objects), (BUCKET, &[OBJECT][..]));
        self.lock.clone()
    }

    fn new_object_ns_lock(&self, bucket: &str, object: &str) -> Arc<dyn RWLocker> {
        assert_eq!((bucket, object), (BUCKET, OBJECT));
        self.lock.clone()
    }

    async fn lock_objects(
        &self,
        ctx: &Ctx,
        _reqs: &[ObjectLockRequest],
    ) -> Result<(LockContext, Box<dyn FnOnce() + Send>)> {
        rejection(ctx, "lock_objects")
    }

    async fn prepare_copy_object(&self, ctx: &Ctx, _spec: CopySpec<'_>) -> Result<CopyObjectPlan> {
        rejection(ctx, "prepare_copy_object")
    }

    async fn shutdown(&self, ctx: &Ctx) -> Result<()> {
        rejection(ctx, "shutdown")
    }

    async fn ns_scanner(
        &self,
        ctx: &Ctx,
        _updates: tokio::sync::mpsc::Sender<DataUsageInfo>,
        want_cycle: u32,
        _scan_mode: admin_types::HealScanMode,
    ) -> Result<()> {
        assert_eq!(want_cycle, 7);
        rejection(ctx, "ns_scanner")
    }

    fn backend_info(&self) -> admin_types::BackendInfo {
        admin_types::BackendInfo { drives_per_set: vec![4, 8], ..Default::default() }
    }

    fn legacy(&self) -> bool {
        true
    }

    async fn storage_info(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        confirm_context(ctx);
        assert!(metrics);
        StorageInfo { backend: self.backend_info(), ..Default::default() }
    }

    async fn local_storage_info(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        confirm_context(ctx);
        assert!(!metrics);
        let backend = admin_types::BackendInfo { drives_per_set: vec![4], ..Default::default() };
        StorageInfo { backend, ..Default::default() }
    }

    async fn make_bucket(&self, ctx: &Ctx, bucket: &str, _options: MakeBucketOptions) -> Result<()> {
        assert_eq!(bucket, BUCKET);
        rejection(ctx, "make_bucket")
    }

    async fn get_bucket_info(&self, ctx: &Ctx, bucket: &str, _options: BucketOptions) -> Result<BucketInfo> {
        assert_eq!(bucket, BUCKET);
        rejection(ctx, "get_bucket_info")
    }

    async fn list_buckets(&self, ctx: &Ctx, _options: BucketOptions) -> Result<Vec<BucketInfo>> {
        rejection(ctx, "list_buckets")
    }

    async fn delete_bucket(&self, ctx: &Ctx, bucket: &str, _options: DeleteBucketOptions) -> Result<()> {
        assert_eq!(bucket, BUCKET);
        rejection(ctx, "delete_bucket")
    }

    async fn list_objects(&self, ctx: &Ctx, _args: ListObjectsArgs<'_>) -> Result<ListObjectsInfo> {
        rejection(ctx, "list_objects")
    }

    async fn list_objects_v2(&self, ctx: &Ctx, _args: ListObjectsV2Args<'_>) -> Result<ListObjectsV2Info> {
        rejection(ctx, "list_objects_v2")
    }

    async fn list_object_versions(&self, ctx: &Ctx, _args: ListVersionsArgs<'_>) -> Result<ListObjectVersionsInfo> {
        rejection(ctx, "list_object_versions")
    }

    async fn walk(
        &self,
        ctx: &Ctx,
        _scope: BucketPrefix<'_>,
        _results: tokio::sync::mpsc::Sender<ItemOrErr<ObjectInfo>>,
        _options: WalkOptions,
    ) -> Result<()> {
        rejection(ctx, "walk")
    }

    async fn get_object_n_info(
        &self,
        ctx: &Ctx,
        object: ObjectRef<'_>,
        request: ReadRequest,
        _options: ObjectOptions,
    ) -> Result<GetObjectReader> {
        confirm_context(ctx);
        assert_eq!(object.bucket, BUCKET);
        *self.last_headers.lock() = Some(request.headers);
        match object.object {
            OBJECT | "interrupted.tar" => Ok(self.object_reader(object.object)),
            _ => rejection(ctx, "get_object_n_info"),
        }
    }

    async fn get_object_info(
        &self,
        ctx: &Ctx,
        bucket: &str,
        object: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        assert_eq!(bucket, BUCKET);
        assert_eq!(object, OBJECT);
        rejection(ctx, "get_object_info")
    }

    async fn put_object(
        &self,
        ctx: &Ctx,
        _object: ObjectRef<'_>,
        _data: PutObjReader,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        rejection(ctx, "put_object")
    }

    async fn copy_object(&self, ctx: &Ctx, _spec: CopySpec<'_>) -> Result<ObjectInfo> {
        rejection(ctx, "copy_object")
    }

    async fn delete_object(
        &self,
        ctx: &Ctx,
        bucket: &str,
        object: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        assert_eq!(bucket, BUCKET);
        assert_eq!(object, OBJECT);
        rejection(ctx, "delete_object")
    }

    async fn delete_objects(
        &self,
        ctx: &Ctx,
        bucket: &str,
        objects: Vec<ObjectToDelete>,
        _options: ObjectOptions,
    ) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        confirm_context(ctx);
        assert_eq!((bucket, objects.len()), (BUCKET, 1));
        (Vec::new(), vec![Some(anyhow::anyhow!("object layer rejected delete_objects"))])
    }

    async fn transition_object(&self, ctx: &Ctx, bucket: &str, object: &str, _options: ObjectOptions) -> Result<()> {
        assert_eq!(bucket, BUCKET);
        assert_eq!(object, OBJECT);
        rejection(ctx, "transition_object")
    }

    async fn restore_transitioned_object(
        &self,
        ctx: &Ctx,
        bucket: &str,
        object: &str,
        _options: ObjectOptions,
    ) -> Result<()> {
        assert_eq!(bucket, BUCKET);
        assert_eq!(object, OBJECT);
        rejection(ctx, "restore_transitioned_object")
    }

    async fn restore_request(
        &self,
        ctx: &Ctx,
        _object: ObjectRef<'_>,
        _options: ObjectOptions,
        _target: ObjectInfo,
    ) -> Result<RestoreRequestStatus> {
        rejection(ctx, "restore_request")
    }

    async fn list_multipart_uploads(&self, ctx: &Ctx, _args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo> {
        rejection(ctx, "list_multipart_uploads")
    }

    async fn new_multipart_upload(
        &self,
        ctx: &Ctx,
        bucket: &str,
        object: &str,
        _options: ObjectOptions,
    ) -> Result<NewMultipartUploadResult> {
        assert_eq!(bucket, BUCKET);
        assert_eq!(object, OBJECT);
        rejection(ctx, "new_multipart_upload")
    }

    async fn copy_object_part(&self, ctx: &Ctx, _spec: CopyPartSpec<'_>) -> Result<PartInfo> {
        rejection(ctx, "copy_object_part")
    }

    async fn put_object_part(
        &self,
        ctx: &Ctx,
        _part: PartRef<'_>,
        _data: PutObjReader,
        _options: ObjectOptions,
    ) -> Result<PartInfo> {
        rejection(ctx, "put_object_part")
    }

    async fn get_multipart_info(
        &self,
        ctx: &Ctx,
        upload: UploadRef<'_>,
        _options: ObjectOptions,
    ) -> Result<MultipartInfo> {
        assert_eq!((upload.bucket, upload.object, upload.upload_id), (BUCKET, OBJECT, "upload-7"));
        rejection(ctx, "get_multipart_info")
    }

    async fn list_object_parts(
        &self,
        ctx: &Ctx,
        upload: UploadRef<'_>,
        _page: PartsPage,
        _options: ObjectOptions,
    ) -> Result<ListPartsInfo> {
        assert_eq!((upload.bucket, upload.object, upload.upload_id), (BUCKET, OBJECT, "upload-7"));
        rejection(ctx, "list_object_parts")
    }

    async fn abort_multipart_upload(&self, ctx: &Ctx, upload: UploadRef<'_>, _options: ObjectOptions) -> Result<()> {
        assert_eq!((upload.bucket, upload.object, upload.upload_id), (BUCKET, OBJECT, "upload-7"));
        rejection(ctx, "abort_multipart_upload")
    }

    async fn complete_multipart_upload(
        &self,
        ctx: &Ctx,
        upload: UploadRef<'_>,
        _uploaded_parts: Vec<CompletePart>,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        assert_eq!((upload.bucket, upload.object, upload.upload_id), (BUCKET, OBJECT, "upload-7"));
        rejection(ctx, "complete_multipart_upload")
    }

    fn get_disks(&self, pool_idx: i32, set_idx: i32) -> Result<Vec<Arc<dyn StorageAPI>>> {
        assert_eq!((pool_idx, set_idx), (0, 1));
        Err(anyhow::anyhow!("set has no available disks"))
    }

    fn set_drive_counts(&self) -> Vec<i32> {
        vec![4, 8]
    }

    async fn heal_format(&self, ctx: &Ctx, _dry_run: bool) -> Result<admin_types::HealResultItem> {
        rejection(ctx, "heal_format")
    }

    async fn heal_bucket(
        &self,
        ctx: &Ctx,
        bucket: &str,
        _options: admin_types::HealOpts,
    ) -> Result<admin_types::HealResultItem> {
        assert_eq!(bucket, BUCKET);
        rejection(ctx, "heal_bucket")
    }

    async fn heal_object(
        &self,
        ctx: &Ctx,
        object: ObjectRef<'_>,
        _version_id: &str,
        _options: admin_types::HealOpts,
    ) -> (admin_types::HealResultItem, Option<Error>) {
        confirm_context(ctx);
        let item = admin_types::HealResultItem {
            bucket: object.bucket.into(),
            object: object.object.into(),
            ..Default::default()
        };
        (item, Some(anyhow::anyhow!("object layer rejected heal_object")))
    }

    async fn heal_objects(
        &self,
        ctx: &Ctx,
        _scope: BucketPrefix<'_>,
        _options: admin_types::HealOpts,
        _f: HealObjectFn,
    ) -> Result<()> {
        rejection(ctx, "heal_objects")
    }

    async fn check_abandoned_parts(
        &self,
        ctx: &Ctx,
        bucket: &str,
        object: &str,
        _options: admin_types::HealOpts,
    ) -> Result<()> {
        assert_eq!(bucket, BUCKET);
        assert_eq!(object, OBJECT);
        rejection(ctx, "check_abandoned_parts")
    }

    async fn health(&self, ctx: &Ctx, _options: HealthOptions) -> HealthResult {
        confirm_context(ctx);
        HealthResult { healthy_read: true, write_quorum: 4, ..Default::default() }
    }

    async fn put_object_metadata(
        &self,
        ctx: &Ctx,
        bucket: &str,
        object: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        assert_eq!(bucket, BUCKET);
        assert_eq!(object, OBJECT);
        rejection(ctx, "put_object_metadata")
    }

    async fn decom_tiered_object(
        &self,
        ctx: &Ctx,
        _object: ObjectRef<'_>,
        _file_info: FileInfo,
        _options: ObjectOptions,
    ) -> Result<()> {
        rejection(ctx, "decom_tiered_object")
    }

    async fn put_object_tags(
        &self,
        ctx: &Ctx,
        _object: ObjectRef<'_>,
        _tags: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        rejection(ctx, "put_object_tags")
    }

    async fn get_object_tags(
        &self,
        ctx: &Ctx,
        bucket: &str,
        object: &str,
        _options: ObjectOptions,
    ) -> Result<Option<tags::Tags>> {
        assert_eq!(bucket, BUCKET);
        assert_eq!(object, OBJECT);
        rejection(ctx, "get_object_tags")
    }

    async fn delete_object_tags(
        &self,
        ctx: &Ctx,
        bucket: &str,
        object: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        assert_eq!(bucket, BUCKET);
        assert_eq!(object, OBJECT);
        rejection(ctx, "delete_object_tags")
    }
}
