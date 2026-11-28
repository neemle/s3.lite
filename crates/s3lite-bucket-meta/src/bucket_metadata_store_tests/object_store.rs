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

use crate::{BUCKET_METADATA_FORMAT, BUCKET_METADATA_VERSION, BucketMetadata};
use s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_time::Timestamp;
use s3lite_types::cmd::StorageError;
use std::sync::Mutex;
use tokio::sync::Notify;

pub(super) struct MetadataStore {
    name: &'static str,
    dirs: SysDirs,
    pub(super) events: Arc<Mutex<Vec<&'static str>>>,
    pub(super) bytes: Mutex<Option<Vec<u8>>>,
    pub(super) read_gate: Option<Arc<Notify>>,
    pub(super) reading: Notify,
    pub(super) list_fails: std::sync::atomic::AtomicBool,
    pub(super) missing_bucket: std::sync::atomic::AtomicBool,
    pub(super) lock_fails: std::sync::atomic::AtomicBool,
    pub(super) write_fails: std::sync::atomic::AtomicBool,
    pub(super) usage_times_out: std::sync::atomic::AtomicBool,
    pub(super) usage: Mutex<Option<Vec<u8>>>,
}

impl MetadataStore {
    pub(super) fn new(name: &'static str, metadata: BucketMetadata) -> Self {
        let mut header = BUCKET_METADATA_FORMAT.to_le_bytes().to_vec();
        header.extend(BUCKET_METADATA_VERSION.to_le_bytes());
        Self {
            name,
            dirs: SysDirs::standard(),
            events: Arc::default(),
            bytes: Mutex::new(Some(metadata.encode_msg(header))),
            read_gate: None,
            reading: Notify::new(),
            list_fails: Default::default(),
            missing_bucket: Default::default(),
            lock_fails: Default::default(),
            write_fails: Default::default(),
            usage_times_out: Default::default(),
            usage: Mutex::new(None),
        }
    }

    fn created(&self) -> Timestamp {
        Timestamp::from_secs_nanos(1_700_000_000, 0)
    }
}

struct MetadataLock {
    events: Arc<Mutex<Vec<&'static str>>>,
    unavailable: bool,
}

#[async_trait]
impl RWLocker for MetadataLock {
    async fn get_lock(&self, ctx: &Ctx, _: &DynamicTimeout) -> Result<LockContext> {
        self.events.lock().unwrap().push("lock");
        if self.unavailable {
            return Err(s3lite_types::cmd::OperationTimedOut::default().into());
        }
        Ok(LockContext {
            ctx: ctx.clone(),
            cancel: None,
        })
    }

    fn unlock_exclusive(&self, _: LockContext) {
        self.events.lock().unwrap().push("unlock");
    }

    async fn get_r_lock(&self, _: &Ctx, _: &DynamicTimeout) -> Result<LockContext> {
        panic!("unexpected shared lock")
    }

    fn r_unlock(&self, _: LockContext) {
        panic!("unexpected shared unlock")
    }
}

#[async_trait]
impl ObjectLayer for MetadataStore {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn sys_dirs(&self) -> &SysDirs {
        &self.dirs
    }

    async fn list_buckets(&self, _: &Ctx, options: BucketOptions) -> Result<Vec<BucketInfo>> {
        assert!(options.no_metadata);
        self.events.lock().unwrap().push("list_buckets");
        if self.list_fails.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(StorageError::DiskAccessDenied.into());
        }
        Ok(vec![BucketInfo {
            name: self.name.into(),
            ..Default::default()
        }])
    }

    async fn heal_bucket(
        &self,
        _: &Ctx,
        name: &str,
        options: admin_types::HealOpts,
    ) -> Result<admin_types::HealResultItem> {
        assert!(options.recreate);
        self.events.lock().unwrap().push("heal_bucket");
        Ok(admin_types::HealResultItem {
            bucket: name.into(),
            ..Default::default()
        })
    }

    async fn heal_format(&self, _: &Ctx, _: bool) -> Result<admin_types::HealResultItem> {
        panic!("unexpected format healing")
    }

    async fn heal_object(
        &self,
        _: &Ctx,
        _: ObjectRef<'_>,
        _: &str,
        _: admin_types::HealOpts,
    ) -> (admin_types::HealResultItem, Option<Error>) {
        panic!("unexpected object healing")
    }

    async fn heal_objects(
        &self,
        _: &Ctx,
        _: BucketPrefix<'_>,
        _: admin_types::HealOpts,
        _: HealObjectFn,
    ) -> Result<()> {
        panic!("unexpected object healing")
    }
    fn new_ns_lock(&self, _bucket: &str, _objects: &[&str]) -> Arc<dyn RWLocker> {
        assert_eq!(_bucket, self.dirs.meta());
        assert_eq!(*_objects, [&format!("buckets/{}/metadata.lock", self.name)]);
        Arc::new(MetadataLock {
            events: self.events.clone(),
            unavailable: self.lock_fails.load(std::sync::atomic::Ordering::Relaxed),
        })
    }

    fn new_object_ns_lock(&self, _bucket: &str, _object: &str) -> Arc<dyn RWLocker> {
        panic!("unexpected metadata object layer call: new_object_ns_lock");
    }

    async fn lock_objects(
        &self,
        _ctx: &Ctx,
        _reqs: &[ObjectLockRequest],
    ) -> Result<(LockContext, Box<dyn FnOnce() + Send>)> {
        panic!("unexpected metadata object layer call: lock_objects");
    }

    async fn prepare_copy_object(&self, _ctx: &Ctx, _spec: CopySpec<'_>) -> Result<CopyObjectPlan> {
        panic!("unexpected metadata object layer call: prepare_copy_object");
    }

    async fn shutdown(&self, _ctx: &Ctx) -> Result<()> {
        panic!("unexpected metadata object layer call: shutdown");
    }

    async fn ns_scanner(
        &self,
        _ctx: &Ctx,
        _updates: tokio::sync::mpsc::Sender<DataUsageInfo>,
        _want_cycle: u32,
        _scan_mode: admin_types::HealScanMode,
    ) -> Result<()> {
        panic!("unexpected metadata object layer call: ns_scanner");
    }

    fn backend_info(&self) -> admin_types::BackendInfo {
        panic!("unexpected metadata object layer call: backend_info");
    }

    fn legacy(&self) -> bool {
        panic!("unexpected metadata object layer call: legacy");
    }

    async fn storage_info(&self, _ctx: &Ctx, _metrics: bool) -> StorageInfo {
        panic!("unexpected metadata object layer call: storage_info");
    }

    async fn local_storage_info(&self, _ctx: &Ctx, _metrics: bool) -> StorageInfo {
        panic!("unexpected metadata object layer call: local_storage_info");
    }

    async fn make_bucket(&self, _ctx: &Ctx, _bucket: &str, _options: MakeBucketOptions) -> Result<()> {
        panic!("unexpected metadata object layer call: make_bucket");
    }

    async fn get_bucket_info(&self, _ctx: &Ctx, _bucket: &str, _options: BucketOptions) -> Result<BucketInfo> {
        assert_eq!(_bucket, self.name);
        assert!(_options.no_metadata);
        self.events.lock().unwrap().push("get_bucket_info");
        if self.missing_bucket.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(s3lite_types::cmd::BucketNotFound {
                bucket: self.name.into(),
                ..Default::default()
            }
            .into());
        }
        Ok(BucketInfo {
            name: self.name.into(),
            created: self.created(),
            ..Default::default()
        })
    }

    async fn delete_bucket(&self, _ctx: &Ctx, _bucket: &str, _options: DeleteBucketOptions) -> Result<()> {
        panic!("unexpected metadata object layer call: delete_bucket");
    }

    async fn list_objects(&self, _ctx: &Ctx, _args: ListObjectsArgs<'_>) -> Result<ListObjectsInfo> {
        panic!("unexpected metadata object layer call: list_objects");
    }

    async fn list_objects_v2(&self, _ctx: &Ctx, _args: ListObjectsV2Args<'_>) -> Result<ListObjectsV2Info> {
        panic!("unexpected metadata object layer call: list_objects_v2");
    }

    async fn list_object_versions(&self, _ctx: &Ctx, _args: ListVersionsArgs<'_>) -> Result<ListObjectVersionsInfo> {
        panic!("unexpected metadata object layer call: list_object_versions");
    }

    async fn walk(
        &self,
        _ctx: &Ctx,
        _scope: BucketPrefix<'_>,
        _results: tokio::sync::mpsc::Sender<ItemOrErr<ObjectInfo>>,
        _options: WalkOptions,
    ) -> Result<()> {
        panic!("unexpected metadata object layer call: walk");
    }

    async fn get_object_n_info(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _request: ReadRequest,
        _options: ObjectOptions,
    ) -> Result<GetObjectReader> {
        assert_eq!(_object.bucket, self.dirs.meta());
        let bytes = if matches!(_object.object, "buckets/.usage.json" | "buckets/.usage.json.bkp") {
            self.events.lock().unwrap().push("read_usage");
            if self.usage_times_out.load(std::sync::atomic::Ordering::Relaxed) {
                return Err(s3lite_types::cmd::OperationTimedOut::default().into());
            }
            if let Some(gate) = &self.read_gate {
                gate.notified().await;
            }
            self.usage.lock().unwrap().clone()
        } else {
            self.events.lock().unwrap().push("read");
            if let Some(gate) = &self.read_gate {
                self.reading.notify_one();
                gate.notified().await;
            }
            if _object.object != format!("buckets/{}/.metadata.bin", self.name) {
                assert!(_object.object.starts_with("buckets/"));
                assert!(_object.object.ends_with("/.metadata.bin"));
                return Err(StorageError::DiskAccessDenied.into());
            }
            self.bytes.lock().unwrap().clone()
        }
        .ok_or(StorageError::DiskAccessDenied)?;
        Ok(GetObjectReader {
            reader: Box::new(std::io::Cursor::new(bytes)),
            obj_info: ObjectInfo::default(),
            clean_up_fns: Vec::new(),
            once: std::sync::Once::new(),
        })
    }

    async fn get_object_info(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected metadata object layer call: get_object_info");
    }

    async fn put_object(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _data: PutObjReader,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        assert_eq!(_object.bucket, self.dirs.meta());
        assert_eq!(_object.object, format!("buckets/{}/.metadata.bin", self.name));
        assert!(_options.max_parity);
        self.events.lock().unwrap().push("write");
        if self.write_fails.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(StorageError::DiskAccessDenied.into());
        }
        let mut bytes = Vec::new();
        let mut source = _data.reader.as_ref().expect("configuration hash reader").as_ref();
        std::io::Read::read_to_end(&mut source, &mut bytes)?;
        *self.bytes.lock().unwrap() = Some(bytes);
        Ok(ObjectInfo::default())
    }

    async fn copy_object(&self, _ctx: &Ctx, _spec: CopySpec<'_>) -> Result<ObjectInfo> {
        panic!("unexpected metadata object layer call: copy_object");
    }

    async fn delete_object(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected metadata object layer call: delete_object");
    }

    async fn delete_objects(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _objects: Vec<ObjectToDelete>,
        _options: ObjectOptions,
    ) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        panic!("unexpected metadata object layer call: delete_objects");
    }

    async fn transition_object(&self, _ctx: &Ctx, _bucket: &str, _object: &str, _options: ObjectOptions) -> Result<()> {
        panic!("unexpected metadata object layer call: transition_object");
    }

    async fn restore_transitioned_object(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<()> {
        panic!("unexpected metadata object layer call: restore_transitioned_object");
    }

    async fn restore_request(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _options: ObjectOptions,
        _target: ObjectInfo,
    ) -> Result<RestoreRequestStatus> {
        panic!("unexpected metadata object layer call: restore_request");
    }

    async fn list_multipart_uploads(&self, _ctx: &Ctx, _args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo> {
        panic!("unexpected metadata object layer call: list_multipart_uploads");
    }

    async fn new_multipart_upload(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<NewMultipartUploadResult> {
        panic!("unexpected metadata object layer call: new_multipart_upload");
    }

    async fn copy_object_part(&self, _ctx: &Ctx, _spec: CopyPartSpec<'_>) -> Result<PartInfo> {
        panic!("unexpected metadata object layer call: copy_object_part");
    }

    async fn put_object_part(
        &self,
        _ctx: &Ctx,
        _part: PartRef<'_>,
        _data: PutObjReader,
        _options: ObjectOptions,
    ) -> Result<PartInfo> {
        panic!("unexpected metadata object layer call: put_object_part");
    }

    async fn get_multipart_info(
        &self,
        _ctx: &Ctx,
        _upload: UploadRef<'_>,
        _options: ObjectOptions,
    ) -> Result<MultipartInfo> {
        panic!("unexpected metadata object layer call: get_multipart_info");
    }

    async fn list_object_parts(
        &self,
        _ctx: &Ctx,
        _upload: UploadRef<'_>,
        _page: PartsPage,
        _options: ObjectOptions,
    ) -> Result<ListPartsInfo> {
        panic!("unexpected metadata object layer call: list_object_parts");
    }

    async fn abort_multipart_upload(&self, _ctx: &Ctx, _upload: UploadRef<'_>, _options: ObjectOptions) -> Result<()> {
        panic!("unexpected metadata object layer call: abort_multipart_upload");
    }

    async fn complete_multipart_upload(
        &self,
        _ctx: &Ctx,
        _upload: UploadRef<'_>,
        _uploaded_parts: Vec<CompletePart>,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected metadata object layer call: complete_multipart_upload");
    }

    fn get_disks(&self, _pool_idx: i32, _set_idx: i32) -> Result<Vec<Arc<dyn StorageAPI>>> {
        panic!("unexpected metadata object layer call: get_disks");
    }

    fn set_drive_counts(&self) -> Vec<i32> {
        panic!("unexpected metadata object layer call: set_drive_counts");
    }

    async fn check_abandoned_parts(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: admin_types::HealOpts,
    ) -> Result<()> {
        panic!("unexpected metadata object layer call: check_abandoned_parts");
    }

    async fn health(&self, _ctx: &Ctx, _options: HealthOptions) -> HealthResult {
        panic!("unexpected metadata object layer call: health");
    }

    async fn put_object_metadata(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected metadata object layer call: put_object_metadata");
    }

    async fn decom_tiered_object(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _file_info: FileInfo,
        _options: ObjectOptions,
    ) -> Result<()> {
        panic!("unexpected metadata object layer call: decom_tiered_object");
    }

    async fn put_object_tags(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _tags: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected metadata object layer call: put_object_tags");
    }

    async fn get_object_tags(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<Option<tags::Tags>> {
        panic!("unexpected metadata object layer call: get_object_tags");
    }

    async fn delete_object_tags(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected metadata object layer call: delete_object_tags");
    }
}
