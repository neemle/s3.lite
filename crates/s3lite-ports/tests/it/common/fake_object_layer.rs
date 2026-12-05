use s3lite_ports::ports::object::*;
use s3lite_ports::ports::storage::*;
use s3lite_admin_types as admin_types;
use s3lite_time::Timestamp;
use anyhow::{Result, anyhow};
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout;
use s3lite_kernel::domain::kernel::miscutil::ItemOrErr;
use s3lite_ports::cmd::engine_vocab::{ObjectLockState, RestoreRequestStatus};
use s3lite_ports::cmd::healing_tracker::HealingTracker;
use s3lite_ports::cmd::iam_cache::{IamCache, new_iam_cache};
use s3lite_ports::cmd::object_api_interface::{
    BucketOptions, DeleteBucketOptions, MakeBucketOptions, ObjectOptions, WalkOptions,
};
use s3lite_ports::cmd::warm_backend::{RemoteVersionID, WarmBackendGetOpts};
use s3lite_ports::ports::iam::{IAMStorageAPI, MappedPolicyKey};
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_types::cmd::{
    BucketInfo, CheckPartsResp, CompletePart, DataUsageInfo, DeleteOptions, DiskInfo,
    DiskInfoOptions, Endpoint, FileInfo, FileInfoVersions, HTTPRangeSpec, ListMultipartsInfo,
    ListObjectVersionsInfo, ListObjectsInfo, ListObjectsV2Info, ListPartsInfo, MultipartInfo,
    NewMultipartUploadResult, ObjectInfo, ObjectPartInfo, PartInfo, RawFileInfo, RenameDataResp,
    RenameOptions, StatInfo, StorageInfo, UpdateMetadataOpts, VolInfo,
};
use s3lite_types::reloc::erasure::{
    BitrotVerifier, CopyObjectPlan, HealObjectFn, HealthOptions, HealthResult, ObjectLockRequest,
    WalkDirOptions,
};
use s3lite_types::reloc::iam::{
    GroupInfo, IAMUserType, IamRevisionIndex, IamWatchEvent, MappedPolicy, MappedPolicyMap,
    PolicyDoc, UserIdentity, UsersSysType,
};
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete};
use s3lite_types::reloc::usage_cache::{DataUsageCache, DataUsageEntry};
use s3lite_types::reloc::xl_consts::ReadOptions;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, AsyncWrite};
use s3lite_etcd::cmd::Options;
use std::any::Any;
use s3lite_s3client::pkg::tags;
use crate::common::unsupported_ctx::unsupported;
use crate::common::fake_storage::FakeStorage;
use crate::common::fake_rw_locker::FakeRWLocker;
use crate::common::broken_reader::BrokenReader;

// ---------------------------------------------------------------------------------------------------------------
// FakeObjectLayer: records the calls of the subset it answers, everything else is `unsupported`.
// ---------------------------------------------------------------------------------------------------------------
#[derive(Default)]
pub struct FakeObjectLayer {
    pub calls: Mutex<Vec<String>>,
    pub buckets: Mutex<Vec<String>>,
    pub body: Mutex<Vec<u8>>,
    pub last_opts: Mutex<Option<ObjectOptions>>,
    pub get_error: Mutex<Option<String>>,
    pub closed: Arc<std::sync::atomic::AtomicUsize>,
    /// The reader of `get_object_n_info` fails on its first read.
    pub read_fails: std::sync::atomic::AtomicBool,
}

impl FakeObjectLayer {
pub fn record(&self, what: impl Into<String>) {
        self.calls.lock().unwrap().push(what.into());
    }

pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

#[async_trait]
impl ObjectLayer for FakeObjectLayer {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn sys_dirs(&self) -> &s3lite_kernel::domain::kernel::sysdirs::SysDirs {
        static SYS: std::sync::OnceLock<s3lite_kernel::domain::kernel::sysdirs::SysDirs> = std::sync::OnceLock::new();
        SYS.get_or_init(|| s3lite_kernel::domain::kernel::sysdirs::SysDirs::new(".s3lite.sys").unwrap())
    }
    fn new_ns_lock(&self, bucket: &str, objects: &[&str]) -> Arc<dyn RWLocker> {
        self.record(format!("NewNSLock {bucket} {}", objects.join(",")));
        Arc::new(FakeRWLocker::default())
    }
    fn new_object_ns_lock(&self, bucket: &str, object: &str) -> Arc<dyn RWLocker> {
        self.record(format!("NewObjectNSLock {bucket}/{object}"));
        Arc::new(FakeRWLocker::default())
    }
    async fn shutdown(&self, ctx: &Ctx) -> Result<()> {
        self.record("Shutdown");
        Ok(())
    }
    fn backend_info(&self) -> admin_types::BackendInfo {
        self.record("BackendInfo");
        admin_types::BackendInfo::default()
    }
    fn legacy(&self) -> bool {
        self.record("Legacy");
        true
    }
    fn set_drive_counts(&self) -> Vec<i32> {
        self.record("SetDriveCounts");
        vec![4, 8]
    }
    fn get_disks(&self, pool_idx: i32, set_idx: i32) -> Result<Vec<Arc<dyn StorageAPI>>> {
        self.record(format!("GetDisks {pool_idx} {set_idx}"));
        Ok(vec![Arc::new(FakeStorage::new("d1")), Arc::new(FakeStorage::new("d2"))])
    }
    async fn make_bucket(&self, ctx: &Ctx, bucket: &str, options: MakeBucketOptions) -> Result<()> {
        self.record(format!("MakeBucket {bucket} lock={} versioning={}", options.lock_enabled, options.versioning_enabled));
        self.buckets.lock().unwrap().push(bucket.to_string());
        Ok(())
    }
    async fn get_bucket_info(&self, ctx: &Ctx, bucket: &str, options: BucketOptions) -> Result<BucketInfo> {
        self.record(format!("GetBucketInfo {bucket} deleted={}", options.deleted));
        if self.buckets.lock().unwrap().iter().any(|bucket_name| bucket_name == bucket) {
            Ok(BucketInfo { name: bucket.to_string(), ..Default::default() })
        } else {
            Err(anyhow!("bucket not found: {bucket}"))
        }
    }
    async fn list_buckets(&self, ctx: &Ctx, options: BucketOptions) -> Result<Vec<BucketInfo>> {
        self.record("ListBuckets");
        Ok(self.buckets.lock().unwrap().iter().map(|bucket_name| BucketInfo { name: bucket_name.clone(), ..Default::default() }).collect())
    }
    async fn delete_bucket(&self, ctx: &Ctx, bucket: &str, options: DeleteBucketOptions) -> Result<()> {
        self.record(format!("DeleteBucket {bucket} force={}", options.force));
        self.buckets.lock().unwrap().retain(|test_bucket| test_bucket != bucket);
        Ok(())
    }
    async fn get_object_info(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        self.record(format!("GetObjectInfo {bucket}/{object} version={}", options.version_id));
        *self.last_opts.lock().unwrap() = Some(options);
        Ok(ObjectInfo { bucket: bucket.to_string(), name: object.to_string(), size: self.body.lock().unwrap().len() as i64, ..Default::default() })
    }
    async fn get_object_n_info(&self, ctx: &Ctx, obj: ObjectRef<'_>, request: ReadRequest, options: ObjectOptions) -> Result<GetObjectReader> {
        let range = match &request.rs {
            Some(byte_range) => format!("{}-{}", byte_range.start, byte_range.end),
            None => "-".to_string(),
        };
        self.record(format!("GetObjectNInfo {}/{} etag={} range={range}", obj.bucket, obj.object, request.headers.get("etag").and_then(|record| record.to_str().ok()).unwrap_or_default()));
        if let Some(get_error) = self.get_error.lock().unwrap().clone() {
            return Err(anyhow!(get_error));
        }
        let slice = self.body.lock().unwrap().clone();
        Ok(GetObjectReader {
            reader: if self.read_fails.load(std::sync::atomic::Ordering::SeqCst) { Box::new(BrokenReader) } else { Box::new(std::io::Cursor::new(slice)) },
            obj_info: ObjectInfo { bucket: obj.bucket.to_string(), name: obj.object.to_string(), ..Default::default() },
            clean_up_fns: {
                let closed = self.closed.clone();
                vec![Box::new(move || {
                    closed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                }) as Box<dyn FnOnce() + Send>]
            },
            once: std::sync::Once::new(),
        })
    }
    async fn delete_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        self.record(format!("DeleteObject {bucket}/{object}"));
        Ok(ObjectInfo { bucket: bucket.to_string(), name: object.to_string(), delete_marker: options.versioned, ..Default::default() })
    }
    async fn delete_objects(&self, ctx: &Ctx, bucket: &str, objects: Vec<ObjectToDelete>, options: ObjectOptions) -> (Vec<DeletedObject>, Vec<Option<anyhow::Error>>) {
        self.record(format!("DeleteObjects {bucket} n={}", objects.len()));
        let n = objects.len();
        (vec![DeletedObject::default(); n], (0..n).map(|_| None).collect())
    }
    async fn storage_info(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        self.record(format!("StorageInfo metrics={metrics}"));
        StorageInfo::default()
    }
    async fn local_storage_info(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        self.record(format!("LocalStorageInfo metrics={metrics}"));
        StorageInfo::default()
    }
    async fn heal_object(&self, ctx: &Ctx, obj: ObjectRef<'_>, version_id: &str, options: admin_types::HealOpts) -> (admin_types::HealResultItem, Option<anyhow::Error>) {
        self.record(format!("HealObject {}/{} {version_id}", obj.bucket, obj.object));
        (admin_types::HealResultItem { bucket: obj.bucket.to_string(), object: obj.object.to_string(), ..Default::default() }, Some(anyhow!("heal failed")))
    }
    async fn health(&self, ctx: &Ctx, options: HealthOptions) -> HealthResult {
        self.record("Health");
        HealthResult::default()
    }
    async fn lock_objects(     &self,     ctx: &Ctx,     reqs: &[ObjectLockRequest],   ) -> Result<(LockContext, Box<dyn FnOnce() + Send>)> {
        unsupported("lockObjects")
    }
    async fn prepare_copy_object(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<CopyObjectPlan> {
        unsupported("prepareCopyObject")
    }
    async fn ns_scanner(     &self,     ctx: &Ctx,     updates: tokio::sync::mpsc::Sender<DataUsageInfo>,     want_cycle: u32,     scan_mode: admin_types::HealScanMode,   ) -> Result<()> {
        unsupported("NSScanner")
    }
    async fn list_objects(&self, ctx: &Ctx, args: ListObjectsArgs<'_>) -> Result<ListObjectsInfo> {
        unsupported("ListObjects")
    }
    async fn list_objects_v2(&self, ctx: &Ctx, args: ListObjectsV2Args<'_>) -> Result<ListObjectsV2Info> {
        unsupported("ListObjectsV2")
    }
    async fn list_object_versions(&self, ctx: &Ctx, args: ListVersionsArgs<'_>) -> Result<ListObjectVersionsInfo> {
        unsupported("ListObjectVersions")
    }
    async fn walk(     &self,     ctx: &Ctx,     scope: BucketPrefix<'_>,     results: tokio::sync::mpsc::Sender<ItemOrErr<ObjectInfo>>,     options: WalkOptions,   ) -> Result<()> {
        unsupported("Walk")
    }
    async fn put_object(     &self,     ctx: &Ctx,     object: ObjectRef<'_>,     data: PutObjReader,     options: ObjectOptions,   ) -> Result<ObjectInfo> {
        unsupported("PutObject")
    }
    async fn copy_object(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<ObjectInfo> {
        unsupported("CopyObject")
    }
    async fn transition_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<()> {
        unsupported("TransitionObject")
    }
    async fn restore_transitioned_object(     &self,     ctx: &Ctx,     bucket: &str,     object: &str,     options: ObjectOptions,   ) -> Result<()> {
        unsupported("RestoreTransitionedObject")
    }
    async fn restore_request(     &self,     ctx: &Ctx,     object: ObjectRef<'_>,     options: ObjectOptions,     target: ObjectInfo,   ) -> Result<RestoreRequestStatus> {
        unsupported("restoreRequest")
    }
    async fn list_multipart_uploads(&self, ctx: &Ctx, args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo> {
        unsupported("ListMultipartUploads")
    }
    async fn new_multipart_upload(     &self,     ctx: &Ctx,     bucket: &str,     object: &str,     options: ObjectOptions,   ) -> Result<NewMultipartUploadResult> {
        unsupported("NewMultipartUpload")
    }
    async fn copy_object_part(&self, ctx: &Ctx, spec: CopyPartSpec<'_>) -> Result<PartInfo> {
        unsupported("CopyObjectPart")
    }
    async fn put_object_part(     &self,     ctx: &Ctx,     part: PartRef<'_>,     data: PutObjReader,     options: ObjectOptions,   ) -> Result<PartInfo> {
        unsupported("PutObjectPart")
    }
    async fn get_multipart_info(     &self,     ctx: &Ctx,     upload: UploadRef<'_>,     options: ObjectOptions,   ) -> Result<MultipartInfo> {
        unsupported("GetMultipartInfo")
    }
    async fn list_object_parts(     &self,     ctx: &Ctx,     upload: UploadRef<'_>,     page: PartsPage,     options: ObjectOptions,   ) -> Result<ListPartsInfo> {
        unsupported("ListObjectParts")
    }
    async fn abort_multipart_upload(&self, ctx: &Ctx, upload: UploadRef<'_>, options: ObjectOptions) -> Result<()> {
        unsupported("AbortMultipartUpload")
    }
    async fn complete_multipart_upload(     &self,     ctx: &Ctx,     upload: UploadRef<'_>,     uploaded_parts: Vec<CompletePart>,     options: ObjectOptions,   ) -> Result<ObjectInfo> {
        unsupported("CompleteMultipartUpload")
    }
    async fn heal_format(&self, ctx: &Ctx, dry_run: bool) -> Result<admin_types::HealResultItem> {
        unsupported("HealFormat")
    }
    async fn heal_bucket(&self, ctx: &Ctx, bucket: &str, options: admin_types::HealOpts) -> Result<admin_types::HealResultItem> {
        unsupported("HealBucket")
    }
    async fn heal_objects(     &self,     ctx: &Ctx,     scope: BucketPrefix<'_>,     options: admin_types::HealOpts,     f: HealObjectFn,   ) -> Result<()> {
        unsupported("HealObjects")
    }
    async fn check_abandoned_parts(     &self,     ctx: &Ctx,     bucket: &str,     object: &str,     options: admin_types::HealOpts,   ) -> Result<()> {
        unsupported("CheckAbandonedParts")
    }
    async fn put_object_metadata(     &self,     ctx: &Ctx,     bucket: &str,     object: &str,     options: ObjectOptions,   ) -> Result<ObjectInfo> {
        unsupported("PutObjectMetadata")
    }
    async fn decom_tiered_object(     &self,     ctx: &Ctx,     object: ObjectRef<'_>,     file_info: FileInfo,     options: ObjectOptions,   ) -> Result<()> {
        unsupported("DecomTieredObject")
    }
    async fn put_object_tags(     &self,     ctx: &Ctx,     object: ObjectRef<'_>,     tags: &str,     options: ObjectOptions,   ) -> Result<ObjectInfo> {
        unsupported("PutObjectTags")
    }
    async fn get_object_tags(     &self,     ctx: &Ctx,     bucket: &str,     object: &str,     options: ObjectOptions,   ) -> Result<Option<tags::Tags>> {
        unsupported("GetObjectTags")
    }
    async fn delete_object_tags(     &self,     ctx: &Ctx,     bucket: &str,     object: &str,     options: ObjectOptions,   ) -> Result<ObjectInfo> {
        unsupported("DeleteObjectTags")
    }
}
