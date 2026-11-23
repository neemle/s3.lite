//! In-memory test doubles of the port traits, written against the public API of `s3lite-ports` only. Every method a
//! test does not need answers with a descriptive error (`unsupported`), so a test that wanders off the covered subset
//! fails loudly instead of observing a made-up value.
#![allow(dead_code, unused_imports, unused_variables)]
use s3lite_time::Timestamp;
use anyhow::{anyhow, Result};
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
use s3lite_ports::ports::object::{
    BucketPrefix, CopyPartSpec, CopySpec, ListObjectsArgs, ListObjectsV2Args, ListUploadsArgs,
    ListVersionsArgs, ObjectLayer, ObjectRef, PartRef, PartsPage, ReadRequest, UploadRef,
};
use s3lite_ports::ports::storage::StorageAPI;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_ports::ports::storage::{
    DeleteVersionOpts, FileSlice, FileSource, NSScannerOpts, RenameMove, StoragePath, VersionLoc,
};
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_types::cmd::{
    BucketInfo, CheckPartsResp, CompletePart, DataUsageInfo, DeleteOptions, DiskInfo, DiskInfoOptions, Endpoint, FileInfo,
    FileInfoVersions, HTTPRangeSpec, ListMultipartsInfo, ListObjectVersionsInfo, ListObjectsInfo, ListObjectsV2Info,
    ListPartsInfo, MultipartInfo, NewMultipartUploadResult, ObjectInfo, ObjectPartInfo, PartInfo, RawFileInfo,
    RenameDataResp, RenameOptions, StatInfo, StorageInfo, UpdateMetadataOpts, VolInfo,
};
use s3lite_types::reloc::erasure::{CopyObjectPlan, ObjectLockRequest, BitrotVerifier, HealObjectFn, HealthOptions, HealthResult, WalkDirOptions};
use s3lite_types::reloc::iam::{
    IamRevisionIndex, IamWatchEvent, GroupInfo, IAMUserType, MappedPolicy, MappedPolicyMap, PolicyDoc, UserIdentity, UsersSysType,
};
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete};
use s3lite_types::reloc::usage_cache::{DataUsageCache, DataUsageEntry};
use s3lite_types::reloc::xl_consts::ReadOptions;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, AsyncWrite};
use s3lite_admin_types as admin_types;
use s3lite_etcd::cmd::Options;
use std::any::Any;
use s3lite_s3client::pkg::tags;

pub fn unsupported<T>(name: &str) -> Result<T> {
    Err(anyhow!("fake: {name} is not part of this test double"))
}

pub fn ctx() -> Ctx {
    Ctx::background()
}

// ---------------------------------------------------------------------------------------------------------------
// FakeStorage: a drive that keeps volumes and files in memory.
// ---------------------------------------------------------------------------------------------------------------
pub struct FakeStorage {
    pub name: String,
    pub id: Mutex<String>,
    pub loc: (isize, isize, isize),
    pub files: Mutex<BTreeMap<(String, String), Vec<u8>>>,
    pub vols: Mutex<Vec<String>>,
    pub deletes: Mutex<Vec<(String, String, bool)>>,
    /// `get_disk_id` fails with this message.
    pub id_error: Mutex<Option<String>>,
}

impl FakeStorage {
    pub fn new(name: &str) -> Self {
        FakeStorage {
            name: name.to_string(),
            id: Mutex::new("drive-1".to_string()),
            loc: (0, 1, 2),
            files: Mutex::new(BTreeMap::new()),
            vols: Mutex::new(Vec::new()),
            deletes: Mutex::new(Vec::new()),
            id_error: Mutex::new(None),
        }
    }
    pub fn file(&self, volume: &str, path: &str) -> Option<Vec<u8>> {
        self.files.lock().unwrap().get(&(volume.to_string(), path.to_string())).cloned()
    }
}

#[async_trait]
impl StorageAPI for FakeStorage {
    fn string(&self) -> String {
        self.name.clone()
    }
    fn is_online(&self) -> bool {
        true
    }
    fn last_conn(&self) -> Timestamp {
        Timestamp::default()
    }
    fn is_local(&self) -> bool {
        true
    }
    fn hostname(&self) -> String {
        String::new()
    }
    fn endpoint(&self) -> Endpoint {
        Endpoint { url: s3lite_urlkit::URL { path: self.name.clone(), ..Default::default() }, is_local: true, ..Default::default() }
    }
    fn close(&self) -> Result<()> {
        Ok(())
    }
    fn get_disk_id(&self) -> Result<String> {
        if let Some(message) = self.id_error.lock().unwrap().clone() {
            return Err(anyhow!(message));
        }
        Ok(self.id.lock().unwrap().clone())
    }
    fn set_disk_id(&self, id: &str) {
        *self.id.lock().unwrap() = id.to_string();
    }
    fn healing(&self) -> Option<HealingTracker> {
        None
    }
    fn get_disk_loc(&self) -> (isize, isize, isize) {
        self.loc
    }
    async fn delete_versions(&self, ctx: &Ctx, volume: String, versions: Vec<FileInfoVersions>, options: DeleteOptions) -> Vec<Option<anyhow::Error>> {
        versions.iter().map(|_| None).collect()
    }
    async fn make_vol(&self, ctx: &Ctx, volume: String) -> Result<()> {
        self.vols.lock().unwrap().push(volume);
        Ok(())
    }
    async fn list_vols(&self, ctx: &Ctx) -> Result<Vec<VolInfo>> {
        Ok(self.vols.lock().unwrap().iter().map(|volume_name| VolInfo { name: volume_name.clone(), ..Default::default() }).collect())
    }
    async fn stat_vol(&self, ctx: &Ctx, volume: String) -> Result<VolInfo> {
        if self.vols.lock().unwrap().contains(&volume) {
            Ok(VolInfo { name: volume, ..Default::default() })
        } else {
            Err(anyhow!("volume not found: {volume}"))
        }
    }
    async fn delete_vol(&self, ctx: &Ctx, volume: String, force_delete: bool) -> Result<()> {
        self.vols.lock().unwrap().retain(|vol| *vol != volume);
        Ok(())
    }
    async fn delete(&self, ctx: &Ctx, volume: String, path: String, options: DeleteOptions) -> Result<()> {
        self.deletes.lock().unwrap().push((volume.clone(), path.clone(), options.recursive));
        match self.files.lock().unwrap().remove(&(volume, path)) {
            Some(_) => Ok(()),
            None => Err(anyhow!("file not found")),
        }
    }
    async fn write_all(&self, ctx: &Ctx, volume: String, path: String, bytes: Vec<u8>) -> Result<()> {
        self.files.lock().unwrap().insert((volume, path), bytes);
        Ok(())
    }
    async fn read_all(&self, ctx: &Ctx, volume: String, path: String) -> Result<Vec<u8>> {
        match self.files.lock().unwrap().get(&(volume.clone(), path.clone())) {
            Some(file_bytes) => Ok(file_bytes.clone()),
            None => Err(anyhow!("file not found: {volume}/{path}")),
        }
    }
    async fn disk_info(&self, ctx: &Ctx, options: DiskInfoOptions) -> Result<DiskInfo> {
        unsupported("DiskInfo")
    }
    async fn ns_scanner(&self, ctx: &Ctx, cache: DataUsageCache, options: NSScannerOpts) -> Result<DataUsageCache> {
        unsupported("NSScanner")
    }
    async fn make_vol_bulk(&self, ctx: &Ctx, volumes: Vec<String>) -> Result<()> {
        unsupported("MakeVolBulk")
    }
    async fn walk_dir(     &self,     ctx: &Ctx,     options: WalkDirOptions,     wr: &mut (dyn AsyncWrite + Unpin + Send),   ) -> Result<()> {
        unsupported("WalkDir")
    }
    async fn delete_version(&self, ctx: &Ctx, path: StoragePath, file_info: FileInfo, del: DeleteVersionOpts) -> Result<()> {
        unsupported("DeleteVersion")
    }
    async fn delete_bulk(&self, ctx: &Ctx, volume: String, paths: Vec<String>) -> Result<()> {
        unsupported("DeleteBulk")
    }
    async fn write_metadata(&self, ctx: &Ctx, origvolume: String, path: StoragePath, file_info: FileInfo) -> Result<()> {
        unsupported("WriteMetadata")
    }
    async fn update_metadata(&self, ctx: &Ctx, path: StoragePath, file_info: FileInfo, options: UpdateMetadataOpts)     -> Result<()> {
        unsupported("UpdateMetadata")
    }
    async fn read_version(&self, ctx: &Ctx, loc: VersionLoc, options: ReadOptions) -> Result<FileInfo> {
        unsupported("ReadVersion")
    }
    async fn read_xl(&self, ctx: &Ctx, volume: String, path: String, read_data: bool) -> Result<RawFileInfo> {
        unsupported("ReadXL")
    }
    async fn rename_data(     &self,     ctx: &Ctx,     mv: RenameMove,     file_info: FileInfo,     options: RenameOptions,   ) -> Result<RenameDataResp> {
        unsupported("RenameData")
    }
    async fn list_dir(&self, ctx: &Ctx, origvolume: String, directory: StoragePath, count: isize) -> Result<Vec<String>> {
        unsupported("ListDir")
    }
    async fn read_file(     &self,     ctx: &Ctx,     path: StoragePath,     destination: FileSlice<'_>,     verifier: Option<&mut BitrotVerifier>,   ) -> Result<i64> {
        unsupported("ReadFile")
    }
    async fn append_file(&self, ctx: &Ctx, volume: String, path: String, buffer: Vec<u8>) -> Result<()> {
        unsupported("AppendFile")
    }
    async fn create_file(&self, ctx: &Ctx, origvolume: String, path: StoragePath, source: FileSource<'_>) -> Result<()> {
        unsupported("CreateFile")
    }
    async fn read_file_stream(     &self,     ctx: &Ctx,     path: StoragePath,     offset: i64,     length: i64,   ) -> Result<Box<dyn AsyncRead + Unpin + Send>> {
        unsupported("ReadFileStream")
    }
    async fn rename_file(&self, ctx: &Ctx, mv: RenameMove) -> Result<()> {
        unsupported("RenameFile")
    }
    async fn rename_part(&self, ctx: &Ctx, mv: RenameMove, metadata: Vec<u8>, skip_parent: String) -> Result<()> {
        unsupported("RenamePart")
    }
    async fn check_parts(     &self,     ctx: &Ctx,     volume: String,     path: String,     file_info: FileInfo,   ) -> Result<Box<CheckPartsResp>> {
        unsupported("CheckParts")
    }
    async fn verify_file(     &self,     ctx: &Ctx,     volume: String,     path: String,     file_info: FileInfo,   ) -> Result<Box<CheckPartsResp>> {
        unsupported("VerifyFile")
    }
    async fn stat_info_file(&self, ctx: &Ctx, volume: String, path: String, glob: bool) -> Result<Vec<StatInfo>> {
        unsupported("StatInfoFile")
    }
    async fn read_parts(     &self,     ctx: &Ctx,     bucket: String,     part_meta_paths: Vec<String>,   ) -> Result<Vec<Option<Box<ObjectPartInfo>>>> {
        unsupported("ReadParts")
    }
    async fn clean_abandoned_data(&self, ctx: &Ctx, volume: String, path: String) -> Result<()> {
        unsupported("CleanAbandonedData")
    }
}

// ---------------------------------------------------------------------------------------------------------------
// FakeRWLocker: counts the unlocks it receives (namespace lock port).
// ---------------------------------------------------------------------------------------------------------------
#[derive(Default)]
pub struct FakeRWLocker {
    pub locks: Mutex<u32>,
    pub rlocks: Mutex<u32>,
    pub unlocks: Mutex<u32>,
    pub runlocks: Mutex<u32>,
}

#[async_trait]
impl RWLocker for FakeRWLocker {
    async fn get_lock(&self, ctx: &Ctx, timeout: &DynamicTimeout) -> Result<LockContext> {
        *self.locks.lock().unwrap() += 1;
        Ok(LockContext::default())
    }
    fn unlock_exclusive(&self, lk_ctx: LockContext) {
        *self.unlocks.lock().unwrap() += 1;
    }
    async fn get_r_lock(&self, ctx: &Ctx, timeout: &DynamicTimeout) -> Result<LockContext> {
        *self.rlocks.lock().unwrap() += 1;
        Ok(LockContext::default())
    }
    fn r_unlock(&self, lk_ctx: LockContext) {
        *self.runlocks.lock().unwrap() += 1;
    }
}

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

/// A reader that never delivers a byte.
pub struct BrokenReader;

impl AsyncRead for BrokenReader {
    fn poll_read(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>, _: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Err(std::io::Error::new(std::io::ErrorKind::ConnectionReset, "disk read failed")))
    }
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
        SYS.get_or_init(|| s3lite_kernel::domain::kernel::sysdirs::SysDirs::new(".minio.sys").unwrap())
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

// ---------------------------------------------------------------------------------------------------------------
// FakeWarmBackend: a tier backend whose three probe calls can be scripted.
// ---------------------------------------------------------------------------------------------------------------
#[derive(Default)]
pub struct FakeWarmBackend {
    pub put_err: Option<fn() -> anyhow::Error>,
    pub get_err: Option<fn() -> anyhow::Error>,
    pub remove_err: Option<fn() -> anyhow::Error>,
    pub calls: Mutex<Vec<String>>,
    pub stored: Mutex<Vec<u8>>,
}

#[async_trait]
impl WarmBackend for FakeWarmBackend {
    async fn put(&self, object: &str, body: Box<dyn AsyncRead + Unpin + Send>, length: i64) -> Result<RemoteVersionID> {
        self.calls.lock().unwrap().push(format!("Put {object} {length}"));
        if let Some(put_err) = self.put_err {
            return Err(put_err());
        }
        let mut body = body;
        let mut buffer = Vec::new();
        tokio::io::AsyncReadExt::read_to_end(&mut body, &mut buffer).await?;
        *self.stored.lock().unwrap() = buffer;
        Ok(RemoteVersionID("v-1".to_string()))
    }
    async fn put_with_meta(&self, object: &str, body: Box<dyn AsyncRead + Unpin + Send>, length: i64, metadata: HashMap<String, String>) -> Result<RemoteVersionID> {
        self.put(object, body, length).await
    }
    async fn get_value(&self, object: &str, rv: RemoteVersionID, options: WarmBackendGetOpts) -> Result<Box<dyn AsyncRead + Unpin + Send>> {
        self.calls.lock().unwrap().push(format!("Get {object} [{rv}]"));
        if let Some(get_err) = self.get_err {
            return Err(get_err());
        }
        Ok(Box::new(std::io::Cursor::new(self.stored.lock().unwrap().clone())))
    }
    async fn remove_entries(&self, object: &str, rv: RemoteVersionID) -> Result<()> {
        self.calls.lock().unwrap().push(format!("Remove {object} [{rv}]"));
        match self.remove_err {
            Some(make_error) => Err(make_error()),
            None => Ok(()),
        }
    }
    async fn in_use(&self) -> Result<bool> {
        Ok(false)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// FakeIamStore: the IAM storage port with an empty cache; the loaders are not part of the double.
// ---------------------------------------------------------------------------------------------------------------
pub struct FakeIamStore {
    pub cache: Arc<parking_lot::RwLock<IamCache>>,
}

impl FakeIamStore {
    pub fn new() -> Self {
        FakeIamStore { cache: Arc::new(parking_lot::RwLock::new(new_iam_cache())) }
    }
}

#[async_trait]
impl IAMStorageAPI for FakeIamStore {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn cache_lock(&self) -> &Arc<parking_lot::RwLock<IamCache>> {
        &self.cache
    }
    fn get_users_sys_type(&self) -> UsersSysType {
        UsersSysType::default()
    }
    fn revision_index(&self) -> Arc<IamRevisionIndex> {
        Arc::new(IamRevisionIndex::default())
    }
    async fn load_policy_doc(&self, ctx: &Ctx, policy: &str, map: &mut HashMap<String, PolicyDoc>) -> Result<()> {
        unsupported("loadPolicyDoc")
    }
    async fn load_policy_doc_with_retry(     &self,     ctx: &Ctx,     policy: &str,     map: &mut HashMap<String, PolicyDoc>,     retries: i64,   ) -> Result<()> {
        unsupported("loadPolicyDocWithRetry")
    }
    async fn load_policy_docs(&self, ctx: &Ctx, map: &mut HashMap<String, PolicyDoc>) -> Result<()> {
        unsupported("loadPolicyDocs")
    }
    async fn load_user(     &self,     ctx: &Ctx,     user: &str,     user_type: IAMUserType,     map: &mut HashMap<String, UserIdentity>,   ) -> Result<()> {
        unsupported("loadUser")
    }
    async fn load_secret_key(&self, ctx: &Ctx, user: &str, user_type: IAMUserType) -> Result<String> {
        unsupported("loadSecretKey")
    }
    async fn load_users(     &self,     ctx: &Ctx,     user_type: IAMUserType,     map: &mut HashMap<String, UserIdentity>,   ) -> Result<()> {
        unsupported("loadUsers")
    }
    async fn load_group(&self, ctx: &Ctx, group: &str, map: &mut HashMap<String, GroupInfo>) -> Result<()> {
        unsupported("loadGroup")
    }
    async fn load_groups(&self, ctx: &Ctx, map: &mut HashMap<String, GroupInfo>) -> Result<()> {
        unsupported("loadGroups")
    }
    async fn load_mapped_policy(     &self,     ctx: &Ctx,     key: MappedPolicyKey<'_>,     mapped_policy_map: &MappedPolicyMap,   ) -> Result<()> {
        unsupported("loadMappedPolicy")
    }
    async fn load_mapped_policy_with_retry(     &self,     ctx: &Ctx,     key: MappedPolicyKey<'_>,     mapped_policy_map: &MappedPolicyMap,     retries: i64,   ) -> Result<()> {
        unsupported("loadMappedPolicyWithRetry")
    }
    async fn load_mapped_policies(     &self,     ctx: &Ctx,     user_type: IAMUserType,     is_group: bool,     mapped_policy_map: &MappedPolicyMap,   ) -> Result<()> {
        unsupported("loadMappedPolicies")
    }
    async fn save_iam_config(     &self,     ctx: &Ctx,     item: &(dyn Any + Send + Sync),     path: &str,     opts: Vec<Options>,   ) -> Result<()> {
        unsupported("saveIAMConfig")
    }
    async fn load_iam_config(&self, ctx: &Ctx, item: &mut (dyn Any + Send + Sync), path: &str) -> Result<()> {
        unsupported("loadIAMConfig")
    }
    async fn delete_iam_config(&self, ctx: &Ctx, path: &str) -> Result<()> {
        unsupported("deleteIAMConfig")
    }
}

// ---------------------------------------------------------------------------------------------------------------
// FakeNetLocker: a locker that grants every lock once per resource and refuses a second writer.
// ---------------------------------------------------------------------------------------------------------------
#[derive(Default)]
pub struct FakeNetLocker {
    pub held: Mutex<Vec<String>>,
    pub closed: Mutex<bool>,
}

#[async_trait]
impl s3lite_ports::ports::locking::NetLocker for FakeNetLocker {
    async fn r_lock(&self, ctx: tokio_util::sync::CancellationToken, args: s3lite_dsync::LockArgs) -> Result<bool> {
        Ok(true)
    }
    async fn lock_exclusive(&self, ctx: tokio_util::sync::CancellationToken, args: s3lite_dsync::LockArgs) -> Result<bool> {
        let mut held = self.held.lock().unwrap();
        if args.resources.iter().any(|resource| held.contains(resource)) {
            return Ok(false);
        }
        held.extend(args.resources.iter().cloned());
        Ok(true)
    }
    async fn r_unlock(&self, ctx: tokio_util::sync::CancellationToken, args: s3lite_dsync::LockArgs) -> Result<bool> {
        Ok(true)
    }
    async fn unlock_exclusive(&self, ctx: tokio_util::sync::CancellationToken, args: s3lite_dsync::LockArgs) -> Result<bool> {
        let mut held = self.held.lock().unwrap();
        let before = held.len();
        held.retain(|test_held| !args.resources.contains(test_held));
        Ok(held.len() != before)
    }
    async fn refresh(&self, ctx: tokio_util::sync::CancellationToken, args: s3lite_dsync::LockArgs) -> Result<bool> {
        Ok(args.resources.iter().all(|resource| self.held.lock().unwrap().contains(resource)))
    }
    async fn force_unlock(&self, ctx: tokio_util::sync::CancellationToken, args: s3lite_dsync::LockArgs) -> Result<bool> {
        self.held.lock().unwrap().clear();
        Ok(true)
    }
    fn string(&self) -> String {
        "fake-locker".to_string()
    }
    fn close(&self) -> Result<()> {
        *self.closed.lock().unwrap() = true;
        Ok(())
    }
    fn is_online(&self) -> bool {
        !*self.closed.lock().unwrap()
    }
    fn is_local(&self) -> bool {
        true
    }
}
