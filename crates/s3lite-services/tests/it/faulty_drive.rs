//! A real drive behind a switchboard: every call goes to the drive under it unless a fault is armed for that call, so a test
//! can make one operation of one drive fail (a rename, a read, a delete) or take the drive offline while the others stay real.
use parking_lot::Mutex;
use anyhow::anyhow;
use async_trait::async_trait;
use crate::prelude::{Error, Result};
use s3lite_crypto::internal::crypto::Type;
use s3lite_ctx::Ctx;
use s3lite_erasure::cmd::ReadAt;
use s3lite_iam::IamStoreSlots;
use s3lite_pools::{ErasureObjectsErasureMultipart4, read_parts, rename_data};
use s3lite_ports::cmd::healing_tracker::HealingTracker;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::{
    DeleteVersionOpts, FileSlice, FileSource, NSScannerOpts, RenameMove, StorageAPI, StoragePath,
    VersionLoc,
};
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::BucketConfigUpdates;
use s3lite_service_core::cmd::hub_ports::{RemoteTargetAdministration, ReplicationStatsUpdates};
use s3lite_types::cmd::{
    CheckPartsResp, DeleteOptions, DiskInfo, DiskInfoOptions, FileInfo, FileInfoVersions,
    HTTPRangeSpecMethods, ObjectPartInfo, RawFileInfo, RenameDataResp, RenameOptions, StatInfo,
    UpdateMetadataOpts, VolInfo, endpoint,
};
use s3lite_types::cmd::endpoint::Endpoint;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_xl_storage::host::XlStorageHost;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;e async_trait::async_trait;
use crate::prelude::{Error, Result};
use s3lite_crypto::internal::crypto::Type;
use s3lite_ctx::Ctx;
use s3lite_erasure::cmd::ReadAt;
use s3lite_iam::IamStoreSlots;
use s3lite_pools::{ErasureObjectsErasureMultipart4, read_parts, rename_data};
use s3lite_ports::cmd::healing_tracker::HealingTracker;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::{
    DeleteVersionOpts, FileSlice, FileSource, NSScannerOpts, RenameMove, StorageAPI, StoragePath,
    VersionLoc,
};
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::BucketConfigUpdates;
use s3lite_service_core::cmd::hub_ports::{RemoteTargetAdministration, ReplicationStatsUpdates};
use s3lite_types::cmd::{
    CheckPartsResp, DeleteOptions, DiskInfo, DiskInfoOptions, FileInfo, FileInfoVersions,
    HTTPRangeSpecMethods, ObjectPartInfo, RawFileInfo, RenameDataResp, RenameOptions, StatInfo,
    UpdateMetadataOpts, VolInfo, endpoint,
};
use s3lite_types::cmd::endpoint::Endpoint;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_xl_storage::host::XlStorageHost;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;e async_trait::async_trait;
use crate::prelude::{Error, Result};
use s3lite_crypto::internal::crypto::Type;
use s3lite_ctx::Ctx;
use s3lite_erasure::cmd::ReadAt;
use s3lite_iam::IamStoreSlots;
use s3lite_pools::{ErasureObjectsErasureMultipart4, read_parts, rename_data};
use s3lite_ports::cmd::healing_tracker::HealingTracker;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::{
    DeleteVersionOpts, FileSlice, FileSource, NSScannerOpts, RenameMove, StorageAPI, StoragePath,
    VersionLoc,
};
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::BucketConfigUpdates;
use s3lite_service_core::cmd::hub_ports::{RemoteTargetAdministration, ReplicationStatsUpdates};
use s3lite_types::cmd::{
    CheckPartsResp, DeleteOptions, DiskInfo, DiskInfoOptions, FileInfo, FileInfoVersions,
    HTTPRangeSpecMethods, ObjectPartInfo, RawFileInfo, RenameDataResp, RenameOptions, StatInfo,
    UpdateMetadataOpts, VolInfo, endpoint,
};
use s3lite_types::cmd::endpoint::Endpoint;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_xl_storage::host::XlStorageHost;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_types::reloc::erasure::{BitrotVerifier, WalkDirOptions};
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_types::reloc::xl_consts::ReadOptions;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::io::{AsyncRead, AsyncWrite};

/// One armed fault: every call of the name fails with the error.
struct Fault {
    call: &'static str,
    error: Arc<dyn Fn() -> Error + Send + Sync>,
}

/// Changes the drive info the drive reports (a drive that is healing, one that is being scanned).
type InfoTweak = Arc<dyn Fn(&mut DiskInfo) + Send + Sync>;

pub struct FaultyDrive {
    inner: Arc<dyn StorageAPI>,
    faults: Mutex<Vec<Fault>>,
    offline: AtomicBool,
    info_tweak: Mutex<Option<InfoTweak>>,
    delays: Mutex<Vec<(&'static str, std::time::Duration)>>,
    tracker: Mutex<Option<HealingTracker>>,
    late_create_error: Mutex<Option<fn() -> StorageError>>,
    remote: AtomicBool,
}

impl FaultyDrive {
    pub fn over(inner: Arc<dyn StorageAPI>) -> Arc<FaultyDrive> {
        Arc::new(FaultyDrive { inner, faults: Mutex::new(Vec::new()), offline: AtomicBool::new(false), info_tweak: Mutex::new(None), delays: Mutex::new(Vec::new()), tracker: Mutex::new(None), late_create_error: Mutex::new(None), remote: AtomicBool::new(false) })
    }

    /// Every later call of that name fails with the error.
    pub fn fail(&self, call: &'static str, error: fn() -> StorageError) {
        self.faults.lock().push(Fault { call, error: Arc::new(move || error().into()) });
    }

    /// Every later call of that name fails with whatever error the function makes.
    pub fn fail_with(&self, call: &'static str, error: impl Fn() -> Error + Send + Sync + 'static) {
        self.faults.lock().push(Fault { call, error: Arc::new(error) });
    }

    /// Every later call of that name waits that long before it goes on.
    pub fn delay(&self, call: &'static str, wait: std::time::Duration) {
        self.delays.lock().push((call, wait));
    }

    /// Writing a file takes in the whole stream and only then fails: the error comes at the close of the writer.
    pub fn fail_create_file_after_reading(&self, error: fn() -> StorageError) {
        *self.late_create_error.lock() = Some(error);
    }

    /// The drive says it is not local.
    pub fn pretend_remote(&self) {
        self.remote.store(true, Ordering::SeqCst);
    }

    /// The drive reports a healing tracker.
    pub fn track_healing(&self, tracker: HealingTracker) {
        *self.tracker.lock() = Some(tracker);
    }

    /// The drive vanishes: it is not online and every call finds no disk.
    pub fn go_offline(&self) {
        self.offline.store(true, Ordering::SeqCst);
    }

    /// Every later drive info of this drive passes through the function.
    pub fn tweak_info(&self, tweak: impl Fn(&mut DiskInfo) + Send + Sync + 'static) {
        *self.info_tweak.lock() = Some(Arc::new(tweak));
    }

    pub fn clear(&self) {
        *self.info_tweak.lock() = None;
        *self.tracker.lock() = None;
        *self.late_create_error.lock() = None;
        self.remote.store(false, Ordering::SeqCst);
        self.delays.lock().clear();
        self.faults.lock().clear();
        self.offline.store(false, Ordering::SeqCst);
    }

    /// The wait armed for the call, then its fault if one is armed.
    async fn gate(&self, call: &'static str) -> Result<()> {
        let wait = self.delays.lock().iter().find(|(name, _)| *name == call).map(|(_, wait)| *wait);
        if let Some(wait) = wait {
            tokio::time::sleep(wait).await;
        }
        self.check(call)
    }

    fn check(&self, call: &'static str) -> Result<()> {
        if self.offline.load(Ordering::SeqCst) {
            return Err(StorageError::DiskNotFound.into());
        }
        match self.faults.lock().iter().find(|fault| fault.call == call) {
            Some(fault) => Err((fault.error)()),
            None => Ok(()),
        }
    }
}

#[async_trait::async_trait]
impl StorageAPI for FaultyDrive {
    fn string(&self) -> String {
        self.inner.string()
    }
    fn is_online(&self) -> bool {
        !self.offline.load(Ordering::SeqCst) && self.inner.is_online()
    }
    fn last_conn(&self) -> s3lite_time::Timestamp {
        self.inner.last_conn()
    }
    fn is_local(&self) -> bool {
        !self.remote.load(Ordering::SeqCst) && self.inner.is_local()
    }
    fn hostname(&self) -> String {
        self.inner.hostname()
    }
    fn endpoint(&self) -> Endpoint {
        self.inner.endpoint()
    }
    fn close(&self) -> Result<()> {
        self.inner.close()
    }
    fn get_disk_id(&self) -> Result<String> {
        self.check("get_disk_id")?;
        self.inner.get_disk_id()
    }
    fn set_disk_id(&self, id: &str) {
        self.inner.set_disk_id(id);
    }
    fn healing(&self) -> Option<HealingTracker> {
        self.tracker.lock().clone().or_else(|| self.inner.healing())
    }
    fn get_disk_loc(&self) -> (isize, isize, isize) {
        self.inner.get_disk_loc()
    }
    async fn disk_info(&self, ctx: &Ctx, options: DiskInfoOptions) -> Result<DiskInfo> {
        self.gate("disk_info").await?;
        let mut info = self.inner.disk_info(ctx, options).await?;
        if let Some(tweak) = self.info_tweak.lock().clone() {
            tweak(&mut info);
        }
        Ok(info)
    }
    async fn ns_scanner(&self, ctx: &Ctx, cache: DataUsageCache, options: NSScannerOpts) -> Result<DataUsageCache> {
        self.gate("ns_scanner").await?;
        self.inner.ns_scanner(ctx, cache, options).await
    }
    async fn make_vol(&self, ctx: &Ctx, volume: String) -> Result<()> {
        self.gate("make_vol").await?;
        self.inner.make_vol(ctx, volume).await
    }
    async fn make_vol_bulk(&self, ctx: &Ctx, volumes: Vec<String>) -> Result<()> {
        self.gate("make_vol_bulk").await?;
        self.inner.make_vol_bulk(ctx, volumes).await
    }
    async fn list_vols(&self, ctx: &Ctx) -> Result<Vec<VolInfo>> {
        self.gate("list_vols").await?;
        self.inner.list_vols(ctx).await
    }
    async fn stat_vol(&self, ctx: &Ctx, volume: String) -> Result<VolInfo> {
        self.gate("stat_vol").await?;
        self.inner.stat_vol(ctx, volume).await
    }
    async fn delete_vol(&self, ctx: &Ctx, volume: String, force_delete: bool) -> Result<()> {
        self.gate("delete_vol").await?;
        self.inner.delete_vol(ctx, volume, force_delete).await
    }
    async fn walk_dir(&self, ctx: &Ctx, options: WalkDirOptions, wr: &mut (dyn AsyncWrite + Unpin + Send)) -> Result<()> {
        self.gate("walk_dir").await?;
        self.inner.walk_dir(ctx, options, wr).await
    }
    async fn delete_version(&self, ctx: &Ctx, path: StoragePath, file_info: FileInfo, del: DeleteVersionOpts) -> Result<()> {
        self.gate("delete_version").await?;
        self.inner.delete_version(ctx, path, file_info, del).await
    }
    async fn delete_versions(&self, ctx: &Ctx, volume: String, versions: Vec<FileInfoVersions>, options: DeleteOptions) -> Vec<Option<anyhow::Error>> {
        if let Err(error) = self.gate("delete_versions").await {
            let message = error.to_string();
            return versions.iter().map(|_| Some(anyhow::anyhow!(message.clone()))).collect();
        }
        self.inner.delete_versions(ctx, volume, versions, options).await
    }
    async fn delete_bulk(&self, ctx: &Ctx, volume: String, paths: Vec<String>) -> Result<()> {
        self.gate("delete_bulk").await?;
        self.inner.delete_bulk(ctx, volume, paths).await
    }
    async fn write_metadata(&self, ctx: &Ctx, origvolume: String, path: StoragePath, file_info: FileInfo) -> Result<()> {
        self.gate("write_metadata").await?;
        self.inner.write_metadata(ctx, origvolume, path, file_info).await
    }
    async fn update_metadata(&self, ctx: &Ctx, path: StoragePath, file_info: FileInfo, options: UpdateMetadataOpts) -> Result<()> {
        self.gate("update_metadata").await?;
        self.inner.update_metadata(ctx, path, file_info, options).await
    }
    async fn read_version(&self, ctx: &Ctx, loc: VersionLoc, options: ReadOptions) -> Result<FileInfo> {
        self.gate("read_version").await?;
        self.inner.read_version(ctx, loc, options).await
    }
    async fn read_xl(&self, ctx: &Ctx, volume: String, path: String, read_data: bool) -> Result<RawFileInfo> {
        self.gate("read_xl").await?;
        self.inner.read_xl(ctx, volume, path, read_data).await
    }
    async fn rename_data(&self, ctx: &Ctx, mv: RenameMove, file_info: FileInfo, options: RenameOptions) -> Result<RenameDataResp> {
        self.gate("rename_data").await?;
        self.inner.rename_data(ctx, mv, file_info, options).await
    }
    async fn list_dir(&self, ctx: &Ctx, origvolume: String, directory: StoragePath, count: isize) -> Result<Vec<String>> {
        self.gate("list_dir").await?;
        self.inner.list_dir(ctx, origvolume, directory, count).await
    }
    async fn read_file(&self, ctx: &Ctx, path: StoragePath, destination: FileSlice<'_>, verifier: Option<&mut BitrotVerifier>) -> Result<i64> {
        self.gate("read_file").await?;
        self.inner.read_file(ctx, path, destination, verifier).await
    }
    async fn append_file(&self, ctx: &Ctx, volume: String, path: String, buffer: Vec<u8>) -> Result<()> {
        self.gate("append_file").await?;
        self.inner.append_file(ctx, volume, path, buffer).await
    }
    async fn create_file(&self, ctx: &Ctx, origvolume: String, path: StoragePath, source: FileSource<'_>) -> Result<()> {
        let late = *self.late_create_error.lock();
        if let Some(error) = late {
            tokio::io::copy(&mut *source.reader, &mut tokio::io::sink()).await?;
            return Err(error().into());
        }
        self.gate("create_file").await?;
        self.inner.create_file(ctx, origvolume, path, source).await
    }
    async fn read_file_stream(&self, ctx: &Ctx, path: StoragePath, offset: i64, length: i64) -> Result<Box<dyn AsyncRead + Unpin + Send>> {
        self.gate("read_file_stream").await?;
        self.inner.read_file_stream(ctx, path, offset, length).await
    }
    async fn rename_file(&self, ctx: &Ctx, mv: RenameMove) -> Result<()> {
        self.gate("rename_file").await?;
        self.inner.rename_file(ctx, mv).await
    }
    async fn rename_part(&self, ctx: &Ctx, mv: RenameMove, metadata: Vec<u8>, skip_parent: String) -> Result<()> {
        self.gate("rename_part").await?;
        self.inner.rename_part(ctx, mv, metadata, skip_parent).await
    }
    async fn check_parts(&self, ctx: &Ctx, volume: String, path: String, file_info: FileInfo) -> Result<Box<CheckPartsResp>> {
        self.gate("check_parts").await?;
        self.inner.check_parts(ctx, volume, path, file_info).await
    }
    async fn delete(&self, ctx: &Ctx, volume: String, path: String, options: DeleteOptions) -> Result<()> {
        self.gate("delete").await?;
        self.inner.delete(ctx, volume, path, options).await
    }
    async fn verify_file(&self, ctx: &Ctx, volume: String, path: String, file_info: FileInfo) -> Result<Box<CheckPartsResp>> {
        self.gate("verify_file").await?;
        self.inner.verify_file(ctx, volume, path, file_info).await
    }
    async fn stat_info_file(&self, ctx: &Ctx, volume: String, path: String, glob: bool) -> Result<Vec<StatInfo>> {
        self.gate("stat_info_file").await?;
        self.inner.stat_info_file(ctx, volume, path, glob).await
    }
    async fn read_parts(&self, ctx: &Ctx, bucket: String, part_meta_paths: Vec<String>) -> Result<Vec<Option<Box<ObjectPartInfo>>>> {
        self.gate("read_parts").await?;
        self.inner.read_parts(ctx, bucket, part_meta_paths).await
    }
    async fn clean_abandoned_data(&self, ctx: &Ctx, volume: String, path: String) -> Result<()> {
        self.gate("clean_abandoned_data").await?;
        self.inner.clean_abandoned_data(ctx, volume, path).await
    }
    async fn write_all(&self, ctx: &Ctx, volume: String, path: String, bytes: Vec<u8>) -> Result<()> {
        self.gate("write_all").await?;
        self.inner.write_all(ctx, volume, path, bytes).await
    }
    async fn read_all(&self, ctx: &Ctx, volume: String, path: String) -> Result<Vec<u8>> {
        self.gate("read_all").await?;
        self.inner.read_all(ctx, volume, path).await
    }
}
