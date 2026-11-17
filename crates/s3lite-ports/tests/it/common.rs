//! In-memory test doubles of the port traits, written against the public API of `s3lite-ports` only. Every method a
//! test does not need answers with a descriptive error (`unsupported`), so a test that wanders off the covered subset
//! fails loudly instead of observing a made-up value.
#![allow(dead_code, unused_imports, unused_variables, non_snake_case)]
use s3lite_time::Timestamp;
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::dynamic_timeouts::dynamicTimeout;
use s3lite_kernel::domain::kernel::miscutil::itemOrErr;
use s3lite_ports::cmd::engine_vocab::{objectLockState, restoreRequestStatus};
use s3lite_ports::cmd::healing_tracker::healingTracker;
use s3lite_ports::cmd::iam_cache::{iamCache, newIamCache};
use s3lite_ports::cmd::object_api_interface::{
    BucketOptions, DeleteBucketOptions, MakeBucketOptions, ObjectOptions, WalkOptions,
};
use s3lite_ports::cmd::warm_backend::{remoteVersionID, WarmBackendGetOpts};
use s3lite_ports::ports::iam::{IAMStorageAPI, MappedPolicyKey};
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ports::ports::object::*;
use s3lite_ports::ports::storage::*;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_types::cmd::{
    BucketInfo, CheckPartsResp, CompletePart, DataUsageInfo, DeleteOptions, DiskInfo, DiskInfoOptions, Endpoint, FileInfo,
    FileInfoVersions, HTTPRangeSpec, ListMultipartsInfo, ListObjectVersionsInfo, ListObjectsInfo, ListObjectsV2Info,
    ListPartsInfo, MultipartInfo, NewMultipartUploadResult, ObjectInfo, ObjectPartInfo, PartInfo, RawFileInfo,
    RenameDataResp, RenameOptions, StatInfo, StorageInfo, UpdateMetadataOpts, VolInfo,
};
use s3lite_types::reloc::erasure::{copyObjectPlan, objectLockRequest, BitrotVerifier, HealObjectFn, HealthOptions, HealthResult, WalkDirOptions};
use s3lite_types::reloc::iam::{
    iamRevisionIndex, iamWatchEvent, GroupInfo, IAMUserType, MappedPolicy, MappedPolicyMap, PolicyDoc, UserIdentity, UsersSysType,
};
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete};
use s3lite_types::reloc::usage_cache::{dataUsageCache, dataUsageEntry};
use s3lite_types::reloc::xl_consts::ReadOptions;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, AsyncWrite};
use s3lite_admin_types as admin_types;
use s3lite_etcd::cmd::options;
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
        }
    }
    pub fn file(&self, volume: &str, path: &str) -> Option<Vec<u8>> {
        self.files.lock().unwrap().get(&(volume.to_string(), path.to_string())).cloned()
    }
}

#[async_trait]
impl StorageAPI for FakeStorage {
    fn String(&self) -> String {
        self.name.clone()
    }
    fn IsOnline(&self) -> bool {
        true
    }
    fn LastConn(&self) -> Timestamp {
        Timestamp::default()
    }
    fn IsLocal(&self) -> bool {
        true
    }
    fn Hostname(&self) -> String {
        String::new()
    }
    fn Endpoint(&self) -> Endpoint {
        Endpoint { URL: s3lite_urlkit::URL { Path: self.name.clone(), ..Default::default() }, IsLocal: true, ..Default::default() }
    }
    fn Close(&self) -> Result<()> {
        Ok(())
    }
    fn GetDiskID(&self) -> Result<String> {
        Ok(self.id.lock().unwrap().clone())
    }
    fn SetDiskID(&self, id: &str) {
        *self.id.lock().unwrap() = id.to_string();
    }
    fn Healing(&self) -> Option<healingTracker> {
        None
    }
    fn GetDiskLoc(&self) -> (isize, isize, isize) {
        self.loc
    }
    async fn DeleteVersions(&self, ctx: &Ctx, volume: String, versions: Vec<FileInfoVersions>, opts: DeleteOptions) -> Vec<Option<anyhow::Error>> {
        versions.iter().map(|_| None).collect()
    }
    async fn MakeVol(&self, ctx: &Ctx, volume: String) -> Result<()> {
        self.vols.lock().unwrap().push(volume);
        Ok(())
    }
    async fn ListVols(&self, ctx: &Ctx) -> Result<Vec<VolInfo>> {
        Ok(self.vols.lock().unwrap().iter().map(|v| VolInfo { Name: v.clone(), ..Default::default() }).collect())
    }
    async fn StatVol(&self, ctx: &Ctx, volume: String) -> Result<VolInfo> {
        if self.vols.lock().unwrap().contains(&volume) {
            Ok(VolInfo { Name: volume, ..Default::default() })
        } else {
            Err(anyhow!("volume not found: {volume}"))
        }
    }
    async fn DeleteVol(&self, ctx: &Ctx, volume: String, forceDelete: bool) -> Result<()> {
        self.vols.lock().unwrap().retain(|v| *v != volume);
        Ok(())
    }
    async fn Delete(&self, ctx: &Ctx, volume: String, path: String, opts: DeleteOptions) -> Result<()> {
        self.deletes.lock().unwrap().push((volume.clone(), path.clone(), opts.Recursive));
        match self.files.lock().unwrap().remove(&(volume, path)) {
            Some(_) => Ok(()),
            None => Err(anyhow!("file not found")),
        }
    }
    async fn WriteAll(&self, ctx: &Ctx, volume: String, path: String, b: Vec<u8>) -> Result<()> {
        self.files.lock().unwrap().insert((volume, path), b);
        Ok(())
    }
    async fn ReadAll(&self, ctx: &Ctx, volume: String, path: String) -> Result<Vec<u8>> {
        match self.files.lock().unwrap().get(&(volume.clone(), path.clone())) {
            Some(b) => Ok(b.clone()),
            None => Err(anyhow!("file not found: {volume}/{path}")),
        }
    }
    async fn DiskInfo(&self, ctx: &Ctx, opts: DiskInfoOptions) -> Result<DiskInfo> {
        unsupported("DiskInfo")
    }
    async fn NSScanner(&self, ctx: &Ctx, cache: dataUsageCache, opts: NSScannerOpts) -> Result<dataUsageCache> {
        unsupported("NSScanner")
    }
    async fn MakeVolBulk(&self, ctx: &Ctx, volumes: Vec<String>) -> Result<()> {
        unsupported("MakeVolBulk")
    }
    async fn WalkDir(     &self,     ctx: &Ctx,     opts: WalkDirOptions,     wr: &mut (dyn AsyncWrite + Unpin + Send),   ) -> Result<()> {
        unsupported("WalkDir")
    }
    async fn DeleteVersion(&self, ctx: &Ctx, p: StoragePath, fi: FileInfo, del: DeleteVersionOpts) -> Result<()> {
        unsupported("DeleteVersion")
    }
    async fn DeleteBulk(&self, ctx: &Ctx, volume: String, paths: Vec<String>) -> Result<()> {
        unsupported("DeleteBulk")
    }
    async fn WriteMetadata(&self, ctx: &Ctx, origvolume: String, p: StoragePath, fi: FileInfo) -> Result<()> {
        unsupported("WriteMetadata")
    }
    async fn UpdateMetadata(&self, ctx: &Ctx, p: StoragePath, fi: FileInfo, opts: UpdateMetadataOpts)     -> Result<()> {
        unsupported("UpdateMetadata")
    }
    async fn ReadVersion(&self, ctx: &Ctx, loc: VersionLoc, opts: ReadOptions) -> Result<FileInfo> {
        unsupported("ReadVersion")
    }
    async fn ReadXL(&self, ctx: &Ctx, volume: String, path: String, readData: bool) -> Result<RawFileInfo> {
        unsupported("ReadXL")
    }
    async fn RenameData(     &self,     ctx: &Ctx,     mv: RenameMove,     fi: FileInfo,     opts: RenameOptions,   ) -> Result<RenameDataResp> {
        unsupported("RenameData")
    }
    async fn ListDir(&self, ctx: &Ctx, origvolume: String, dir: StoragePath, count: isize) -> Result<Vec<String>> {
        unsupported("ListDir")
    }
    async fn ReadFile(     &self,     ctx: &Ctx,     p: StoragePath,     dst: FileSlice<'_>,     verifier: Option<&mut BitrotVerifier>,   ) -> Result<i64> {
        unsupported("ReadFile")
    }
    async fn AppendFile(&self, ctx: &Ctx, volume: String, path: String, buf: Vec<u8>) -> Result<()> {
        unsupported("AppendFile")
    }
    async fn CreateFile(&self, ctx: &Ctx, origvolume: String, p: StoragePath, src: FileSource<'_>) -> Result<()> {
        unsupported("CreateFile")
    }
    async fn ReadFileStream(     &self,     ctx: &Ctx,     p: StoragePath,     offset: i64,     length: i64,   ) -> Result<Box<dyn AsyncRead + Unpin + Send>> {
        unsupported("ReadFileStream")
    }
    async fn RenameFile(&self, ctx: &Ctx, mv: RenameMove) -> Result<()> {
        unsupported("RenameFile")
    }
    async fn RenamePart(&self, ctx: &Ctx, mv: RenameMove, meta: Vec<u8>, skipParent: String) -> Result<()> {
        unsupported("RenamePart")
    }
    async fn CheckParts(     &self,     ctx: &Ctx,     volume: String,     path: String,     fi: FileInfo,   ) -> Result<Box<CheckPartsResp>> {
        unsupported("CheckParts")
    }
    async fn VerifyFile(     &self,     ctx: &Ctx,     volume: String,     path: String,     fi: FileInfo,   ) -> Result<Box<CheckPartsResp>> {
        unsupported("VerifyFile")
    }
    async fn StatInfoFile(&self, ctx: &Ctx, volume: String, path: String, glob: bool) -> Result<Vec<StatInfo>> {
        unsupported("StatInfoFile")
    }
    async fn ReadParts(     &self,     ctx: &Ctx,     bucket: String,     partMetaPaths: Vec<String>,   ) -> Result<Vec<Option<Box<ObjectPartInfo>>>> {
        unsupported("ReadParts")
    }
    async fn CleanAbandonedData(&self, ctx: &Ctx, volume: String, path: String) -> Result<()> {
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
    async fn GetLock(&self, ctx: &Ctx, timeout: &dynamicTimeout) -> Result<LockContext> {
        *self.locks.lock().unwrap() += 1;
        Ok(LockContext::default())
    }
    fn Unlock(&self, lkCtx: LockContext) {
        *self.unlocks.lock().unwrap() += 1;
    }
    async fn GetRLock(&self, ctx: &Ctx, timeout: &dynamicTimeout) -> Result<LockContext> {
        *self.rlocks.lock().unwrap() += 1;
        Ok(LockContext::default())
    }
    fn RUnlock(&self, lkCtx: LockContext) {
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
    fn NewNSLock(&self, bucket: &str, objects: &[&str]) -> Arc<dyn RWLocker> {
        self.record(format!("NewNSLock {bucket} {}", objects.join(",")));
        Arc::new(FakeRWLocker::default())
    }
    fn NewObjectNSLock(&self, bucket: &str, object: &str) -> Arc<dyn RWLocker> {
        self.record(format!("NewObjectNSLock {bucket}/{object}"));
        Arc::new(FakeRWLocker::default())
    }
    async fn Shutdown(&self, ctx: &Ctx) -> Result<()> {
        self.record("Shutdown");
        Ok(())
    }
    fn BackendInfo(&self) -> admin_types::BackendInfo {
        self.record("BackendInfo");
        admin_types::BackendInfo::default()
    }
    fn Legacy(&self) -> bool {
        self.record("Legacy");
        true
    }
    fn SetDriveCounts(&self) -> Vec<i32> {
        self.record("SetDriveCounts");
        vec![4, 8]
    }
    fn GetDisks(&self, poolIdx: i32, setIdx: i32) -> Result<Vec<Arc<dyn StorageAPI>>> {
        self.record(format!("GetDisks {poolIdx} {setIdx}"));
        Ok(vec![Arc::new(FakeStorage::new("d1")), Arc::new(FakeStorage::new("d2"))])
    }
    async fn MakeBucket(&self, ctx: &Ctx, bucket: &str, opts: MakeBucketOptions) -> Result<()> {
        self.record(format!("MakeBucket {bucket} lock={} versioning={}", opts.LockEnabled, opts.VersioningEnabled));
        self.buckets.lock().unwrap().push(bucket.to_string());
        Ok(())
    }
    async fn GetBucketInfo(&self, ctx: &Ctx, bucket: &str, opts: BucketOptions) -> Result<BucketInfo> {
        self.record(format!("GetBucketInfo {bucket} deleted={}", opts.Deleted));
        if self.buckets.lock().unwrap().iter().any(|b| b == bucket) {
            Ok(BucketInfo { Name: bucket.to_string(), ..Default::default() })
        } else {
            Err(anyhow!("bucket not found: {bucket}"))
        }
    }
    async fn ListBuckets(&self, ctx: &Ctx, opts: BucketOptions) -> Result<Vec<BucketInfo>> {
        self.record("ListBuckets");
        Ok(self.buckets.lock().unwrap().iter().map(|b| BucketInfo { Name: b.clone(), ..Default::default() }).collect())
    }
    async fn DeleteBucket(&self, ctx: &Ctx, bucket: &str, opts: DeleteBucketOptions) -> Result<()> {
        self.record(format!("DeleteBucket {bucket} force={}", opts.Force));
        self.buckets.lock().unwrap().retain(|b| b != bucket);
        Ok(())
    }
    async fn GetObjectInfo(&self, ctx: &Ctx, bucket: &str, object: &str, opts: ObjectOptions) -> Result<ObjectInfo> {
        self.record(format!("GetObjectInfo {bucket}/{object} version={}", opts.VersionID));
        *self.last_opts.lock().unwrap() = Some(opts);
        Ok(ObjectInfo { Bucket: bucket.to_string(), Name: object.to_string(), Size: self.body.lock().unwrap().len() as i64, ..Default::default() })
    }
    async fn GetObjectNInfo(&self, ctx: &Ctx, obj: ObjectRef<'_>, req: ReadRequest, opts: ObjectOptions) -> Result<GetObjectReader> {
        let range = match &req.rs {
            Some(r) => format!("{}-{}", r.Start, r.End),
            None => "-".to_string(),
        };
        self.record(format!("GetObjectNInfo {}/{} etag={} range={range}", obj.bucket, obj.object, req.h.get("etag").and_then(|v| v.to_str().ok()).unwrap_or_default()));
        if let Some(m) = self.get_error.lock().unwrap().clone() {
            return Err(anyhow!(m));
        }
        let slice = self.body.lock().unwrap().clone();
        Ok(GetObjectReader {
            Reader: Box::new(std::io::Cursor::new(slice)),
            ObjInfo: ObjectInfo { Bucket: obj.bucket.to_string(), Name: obj.object.to_string(), ..Default::default() },
            cleanUpFns: {
                let closed = self.closed.clone();
                vec![Box::new(move || {
                    closed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                }) as Box<dyn FnOnce() + Send>]
            },
            once: std::sync::Once::new(),
        })
    }
    async fn DeleteObject(&self, ctx: &Ctx, bucket: &str, object: &str, opts: ObjectOptions) -> Result<ObjectInfo> {
        self.record(format!("DeleteObject {bucket}/{object}"));
        Ok(ObjectInfo { Bucket: bucket.to_string(), Name: object.to_string(), DeleteMarker: opts.Versioned, ..Default::default() })
    }
    async fn DeleteObjects(&self, ctx: &Ctx, bucket: &str, objects: Vec<ObjectToDelete>, opts: ObjectOptions) -> (Vec<DeletedObject>, Vec<Option<anyhow::Error>>) {
        self.record(format!("DeleteObjects {bucket} n={}", objects.len()));
        let n = objects.len();
        (vec![DeletedObject::default(); n], (0..n).map(|_| None).collect())
    }
    async fn StorageInfo(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        self.record(format!("StorageInfo metrics={metrics}"));
        StorageInfo::default()
    }
    async fn LocalStorageInfo(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        self.record(format!("LocalStorageInfo metrics={metrics}"));
        StorageInfo::default()
    }
    async fn HealObject(&self, ctx: &Ctx, obj: ObjectRef<'_>, versionID: &str, opts: admin_types::HealOpts) -> (admin_types::HealResultItem, Option<anyhow::Error>) {
        self.record(format!("HealObject {}/{} {versionID}", obj.bucket, obj.object));
        (admin_types::HealResultItem { Bucket: obj.bucket.to_string(), Object: obj.object.to_string(), ..Default::default() }, Some(anyhow!("heal failed")))
    }
    async fn Health(&self, ctx: &Ctx, opts: HealthOptions) -> HealthResult {
        self.record("Health");
        HealthResult::default()
    }
    async fn lockObjects(     &self,     ctx: &Ctx,     reqs: &[objectLockRequest],   ) -> Result<(LockContext, Box<dyn FnOnce() + Send>)> {
        unsupported("lockObjects")
    }
    async fn prepareCopyObject(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<copyObjectPlan> {
        unsupported("prepareCopyObject")
    }
    async fn NSScanner(     &self,     ctx: &Ctx,     updates: tokio::sync::mpsc::Sender<DataUsageInfo>,     wantCycle: u32,     scanMode: admin_types::HealScanMode,   ) -> Result<()> {
        unsupported("NSScanner")
    }
    async fn ListObjects(&self, ctx: &Ctx, args: ListObjectsArgs<'_>) -> Result<ListObjectsInfo> {
        unsupported("ListObjects")
    }
    async fn ListObjectsV2(&self, ctx: &Ctx, args: ListObjectsV2Args<'_>) -> Result<ListObjectsV2Info> {
        unsupported("ListObjectsV2")
    }
    async fn ListObjectVersions(&self, ctx: &Ctx, args: ListVersionsArgs<'_>) -> Result<ListObjectVersionsInfo> {
        unsupported("ListObjectVersions")
    }
    async fn Walk(     &self,     ctx: &Ctx,     scope: BucketPrefix<'_>,     results: tokio::sync::mpsc::Sender<itemOrErr<ObjectInfo>>,     opts: WalkOptions,   ) -> Result<()> {
        unsupported("Walk")
    }
    async fn PutObject(     &self,     ctx: &Ctx,     obj: ObjectRef<'_>,     data: PutObjReader,     opts: ObjectOptions,   ) -> Result<ObjectInfo> {
        unsupported("PutObject")
    }
    async fn CopyObject(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<ObjectInfo> {
        unsupported("CopyObject")
    }
    async fn TransitionObject(&self, ctx: &Ctx, bucket: &str, object: &str, opts: ObjectOptions) -> Result<()> {
        unsupported("TransitionObject")
    }
    async fn RestoreTransitionedObject(     &self,     ctx: &Ctx,     bucket: &str,     object: &str,     opts: ObjectOptions,   ) -> Result<()> {
        unsupported("RestoreTransitionedObject")
    }
    async fn restoreRequest(     &self,     ctx: &Ctx,     obj: ObjectRef<'_>,     opts: ObjectOptions,     target: ObjectInfo,   ) -> Result<restoreRequestStatus> {
        unsupported("restoreRequest")
    }
    async fn ListMultipartUploads(&self, ctx: &Ctx, args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo> {
        unsupported("ListMultipartUploads")
    }
    async fn NewMultipartUpload(     &self,     ctx: &Ctx,     bucket: &str,     object: &str,     opts: ObjectOptions,   ) -> Result<NewMultipartUploadResult> {
        unsupported("NewMultipartUpload")
    }
    async fn CopyObjectPart(&self, ctx: &Ctx, spec: CopyPartSpec<'_>) -> Result<PartInfo> {
        unsupported("CopyObjectPart")
    }
    async fn PutObjectPart(     &self,     ctx: &Ctx,     part: PartRef<'_>,     data: PutObjReader,     opts: ObjectOptions,   ) -> Result<PartInfo> {
        unsupported("PutObjectPart")
    }
    async fn GetMultipartInfo(     &self,     ctx: &Ctx,     upload: UploadRef<'_>,     opts: ObjectOptions,   ) -> Result<MultipartInfo> {
        unsupported("GetMultipartInfo")
    }
    async fn ListObjectParts(     &self,     ctx: &Ctx,     upload: UploadRef<'_>,     page: PartsPage,     opts: ObjectOptions,   ) -> Result<ListPartsInfo> {
        unsupported("ListObjectParts")
    }
    async fn AbortMultipartUpload(&self, ctx: &Ctx, upload: UploadRef<'_>, opts: ObjectOptions) -> Result<()> {
        unsupported("AbortMultipartUpload")
    }
    async fn CompleteMultipartUpload(     &self,     ctx: &Ctx,     upload: UploadRef<'_>,     uploadedParts: Vec<CompletePart>,     opts: ObjectOptions,   ) -> Result<ObjectInfo> {
        unsupported("CompleteMultipartUpload")
    }
    async fn HealFormat(&self, ctx: &Ctx, dryRun: bool) -> Result<admin_types::HealResultItem> {
        unsupported("HealFormat")
    }
    async fn HealBucket(&self, ctx: &Ctx, bucket: &str, opts: admin_types::HealOpts) -> Result<admin_types::HealResultItem> {
        unsupported("HealBucket")
    }
    async fn HealObjects(     &self,     ctx: &Ctx,     scope: BucketPrefix<'_>,     opts: admin_types::HealOpts,     f: HealObjectFn,   ) -> Result<()> {
        unsupported("HealObjects")
    }
    async fn CheckAbandonedParts(     &self,     ctx: &Ctx,     bucket: &str,     object: &str,     opts: admin_types::HealOpts,   ) -> Result<()> {
        unsupported("CheckAbandonedParts")
    }
    async fn PutObjectMetadata(     &self,     ctx: &Ctx,     bucket: &str,     object: &str,     opts: ObjectOptions,   ) -> Result<ObjectInfo> {
        unsupported("PutObjectMetadata")
    }
    async fn DecomTieredObject(     &self,     ctx: &Ctx,     obj: ObjectRef<'_>,     fi: FileInfo,     opts: ObjectOptions,   ) -> Result<()> {
        unsupported("DecomTieredObject")
    }
    async fn PutObjectTags(     &self,     ctx: &Ctx,     obj: ObjectRef<'_>,     tags: &str,     opts: ObjectOptions,   ) -> Result<ObjectInfo> {
        unsupported("PutObjectTags")
    }
    async fn GetObjectTags(     &self,     ctx: &Ctx,     bucket: &str,     object: &str,     opts: ObjectOptions,   ) -> Result<Option<tags::Tags>> {
        unsupported("GetObjectTags")
    }
    async fn DeleteObjectTags(     &self,     ctx: &Ctx,     bucket: &str,     object: &str,     opts: ObjectOptions,   ) -> Result<ObjectInfo> {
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
    async fn Put(&self, object: &str, r: Box<dyn AsyncRead + Unpin + Send>, length: i64) -> Result<remoteVersionID> {
        self.calls.lock().unwrap().push(format!("Put {object} {length}"));
        if let Some(e) = self.put_err {
            return Err(e());
        }
        let mut r = r;
        let mut buf = Vec::new();
        tokio::io::AsyncReadExt::read_to_end(&mut r, &mut buf).await?;
        *self.stored.lock().unwrap() = buf;
        Ok(remoteVersionID("v-1".to_string()))
    }
    async fn PutWithMeta(&self, object: &str, r: Box<dyn AsyncRead + Unpin + Send>, length: i64, meta: HashMap<String, String>) -> Result<remoteVersionID> {
        self.Put(object, r, length).await
    }
    async fn Get(&self, object: &str, rv: remoteVersionID, opts: WarmBackendGetOpts) -> Result<Box<dyn AsyncRead + Unpin + Send>> {
        self.calls.lock().unwrap().push(format!("Get {object} [{rv}]"));
        if let Some(e) = self.get_err {
            return Err(e());
        }
        Ok(Box::new(std::io::Cursor::new(self.stored.lock().unwrap().clone())))
    }
    async fn Remove(&self, object: &str, rv: remoteVersionID) -> Result<()> {
        self.calls.lock().unwrap().push(format!("Remove {object} [{rv}]"));
        match self.remove_err {
            Some(e) => Err(e()),
            None => Ok(()),
        }
    }
    async fn InUse(&self) -> Result<bool> {
        Ok(false)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// FakeIamStore: the IAM storage port with an empty cache; the loaders are not part of the double.
// ---------------------------------------------------------------------------------------------------------------
pub struct FakeIamStore {
    pub cache: Arc<parking_lot::RwLock<iamCache>>,
}

impl FakeIamStore {
    pub fn new() -> Self {
        FakeIamStore { cache: Arc::new(parking_lot::RwLock::new(newIamCache())) }
    }
}

#[async_trait]
impl IAMStorageAPI for FakeIamStore {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn cacheLock(&self) -> &Arc<parking_lot::RwLock<iamCache>> {
        &self.cache
    }
    fn getUsersSysType(&self) -> UsersSysType {
        UsersSysType::default()
    }
    fn revisionIndex(&self) -> Arc<iamRevisionIndex> {
        Arc::new(iamRevisionIndex::default())
    }
    async fn loadPolicyDoc(&self, ctx: &Ctx, policy: &str, m: &mut HashMap<String, PolicyDoc>) -> Result<()> {
        unsupported("loadPolicyDoc")
    }
    async fn loadPolicyDocWithRetry(     &self,     ctx: &Ctx,     policy: &str,     m: &mut HashMap<String, PolicyDoc>,     retries: i64,   ) -> Result<()> {
        unsupported("loadPolicyDocWithRetry")
    }
    async fn loadPolicyDocs(&self, ctx: &Ctx, m: &mut HashMap<String, PolicyDoc>) -> Result<()> {
        unsupported("loadPolicyDocs")
    }
    async fn loadUser(     &self,     ctx: &Ctx,     user: &str,     userType: IAMUserType,     m: &mut HashMap<String, UserIdentity>,   ) -> Result<()> {
        unsupported("loadUser")
    }
    async fn loadSecretKey(&self, ctx: &Ctx, user: &str, userType: IAMUserType) -> Result<String> {
        unsupported("loadSecretKey")
    }
    async fn loadUsers(     &self,     ctx: &Ctx,     userType: IAMUserType,     m: &mut HashMap<String, UserIdentity>,   ) -> Result<()> {
        unsupported("loadUsers")
    }
    async fn loadGroup(&self, ctx: &Ctx, group: &str, m: &mut HashMap<String, GroupInfo>) -> Result<()> {
        unsupported("loadGroup")
    }
    async fn loadGroups(&self, ctx: &Ctx, m: &mut HashMap<String, GroupInfo>) -> Result<()> {
        unsupported("loadGroups")
    }
    async fn loadMappedPolicy(     &self,     ctx: &Ctx,     key: MappedPolicyKey<'_>,     m: &MappedPolicyMap,   ) -> Result<()> {
        unsupported("loadMappedPolicy")
    }
    async fn loadMappedPolicyWithRetry(     &self,     ctx: &Ctx,     key: MappedPolicyKey<'_>,     m: &MappedPolicyMap,     retries: i64,   ) -> Result<()> {
        unsupported("loadMappedPolicyWithRetry")
    }
    async fn loadMappedPolicies(     &self,     ctx: &Ctx,     userType: IAMUserType,     isGroup: bool,     m: &MappedPolicyMap,   ) -> Result<()> {
        unsupported("loadMappedPolicies")
    }
    async fn saveIAMConfig(     &self,     ctx: &Ctx,     item: &(dyn Any + Send + Sync),     path: &str,     opts: Vec<options>,   ) -> Result<()> {
        unsupported("saveIAMConfig")
    }
    async fn loadIAMConfig(&self, ctx: &Ctx, item: &mut (dyn Any + Send + Sync), path: &str) -> Result<()> {
        unsupported("loadIAMConfig")
    }
    async fn deleteIAMConfig(&self, ctx: &Ctx, path: &str) -> Result<()> {
        unsupported("deleteIAMConfig")
    }
    async fn listIAMConfigPaths(&self, ctx: &Ctx) -> Result<Vec<String>> {
        unsupported("listIAMConfigPaths")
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
    async fn RLock(&self, ctx: tokio_util::sync::CancellationToken, args: s3lite_dsync::LockArgs) -> Result<bool> {
        Ok(true)
    }
    async fn Lock(&self, ctx: tokio_util::sync::CancellationToken, args: s3lite_dsync::LockArgs) -> Result<bool> {
        let mut held = self.held.lock().unwrap();
        if args.Resources.iter().any(|r| held.contains(r)) {
            return Ok(false);
        }
        held.extend(args.Resources.iter().cloned());
        Ok(true)
    }
    async fn RUnlock(&self, ctx: tokio_util::sync::CancellationToken, args: s3lite_dsync::LockArgs) -> Result<bool> {
        Ok(true)
    }
    async fn Unlock(&self, ctx: tokio_util::sync::CancellationToken, args: s3lite_dsync::LockArgs) -> Result<bool> {
        let mut held = self.held.lock().unwrap();
        let before = held.len();
        held.retain(|r| !args.Resources.contains(r));
        Ok(held.len() != before)
    }
    async fn Refresh(&self, ctx: tokio_util::sync::CancellationToken, args: s3lite_dsync::LockArgs) -> Result<bool> {
        Ok(args.Resources.iter().all(|r| self.held.lock().unwrap().contains(r)))
    }
    async fn ForceUnlock(&self, ctx: tokio_util::sync::CancellationToken, args: s3lite_dsync::LockArgs) -> Result<bool> {
        self.held.lock().unwrap().clear();
        Ok(true)
    }
    fn String(&self) -> String {
        "fake-locker".to_string()
    }
    fn Close(&self) -> Result<()> {
        *self.closed.lock().unwrap() = true;
        Ok(())
    }
    fn IsOnline(&self) -> bool {
        !*self.closed.lock().unwrap()
    }
    fn IsLocal(&self) -> bool {
        true
    }
}
