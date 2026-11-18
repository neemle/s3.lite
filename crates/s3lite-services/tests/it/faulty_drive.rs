//! A real drive behind a switchboard: every call goes to the drive under it unless a fault is armed for that call, so a test
//! can make one operation of one drive fail (a rename, a read, a delete) or take the drive offline while the others stay real.
use parking_lot::Mutex;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::{DeleteVersionOpts, FileSlice, FileSource, NSScannerOpts, RenameMove, StorageAPI, StoragePath, VersionLoc};
use s3lite_services::cmd::*;
use s3lite_types::reloc::erasure::{BitrotVerifier, WalkDirOptions};
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_types::reloc::xl_consts::ReadOptions;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::io::{AsyncRead, AsyncWrite};

/// One armed fault: the named call fails with the error until `remaining` calls were failed (forever when it is none).
struct Fault {
    call: &'static str,
    error: fn() -> StorageError,
    skip: usize,
    remaining: Option<usize>,
}

/// Changes the drive info the drive reports (a drive that is healing, one that is being scanned).
type InfoTweak = Arc<dyn Fn(&mut DiskInfo) + Send + Sync>;

pub struct FaultyDrive {
    inner: Arc<dyn StorageAPI>,
    faults: Mutex<Vec<Fault>>,
    offline: AtomicBool,
    info_tweak: Mutex<Option<InfoTweak>>,
}

impl FaultyDrive {
    pub fn over(inner: Arc<dyn StorageAPI>) -> Arc<FaultyDrive> {
        Arc::new(FaultyDrive { inner, faults: Mutex::new(Vec::new()), offline: AtomicBool::new(false), info_tweak: Mutex::new(None) })
    }

    /// Every later call of that name fails with the error.
    pub fn fail(&self, call: &'static str, error: fn() -> StorageError) {
        self.faults.lock().push(Fault { call, error, skip: 0, remaining: None });
    }

    /// The next `count` calls of that name fail, the ones after them are real again.
    pub fn fail_next(&self, call: &'static str, error: fn() -> StorageError, count: usize) {
        self.faults.lock().push(Fault { call, error, skip: 0, remaining: Some(count) });
    }

    /// The first `skip` calls of that name are real, the next `count` fail.
    pub fn fail_after(&self, call: &'static str, error: fn() -> StorageError, skip: usize, count: usize) {
        self.faults.lock().push(Fault { call, error, skip, remaining: Some(count) });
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
        self.faults.lock().clear();
        self.offline.store(false, Ordering::SeqCst);
    }

    fn check(&self, call: &'static str) -> Result<()> {
        if self.offline.load(Ordering::SeqCst) {
            return Err(StorageError::DiskNotFound.into());
        }
        let mut faults = self.faults.lock();
        for fault in faults.iter_mut().filter(|fault| fault.call == call) {
            if fault.skip > 0 {
                fault.skip -= 1;
                continue;
            }
            match &mut fault.remaining {
                Some(0) => continue,
                Some(remaining) => *remaining -= 1,
                None => {}
            }
            return Err((fault.error)().into());
        }
        Ok(())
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
        self.inner.is_local()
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
        self.inner.healing()
    }
    fn get_disk_loc(&self) -> (isize, isize, isize) {
        self.inner.get_disk_loc()
    }
    async fn disk_info(&self, ctx: &Ctx, options: DiskInfoOptions) -> Result<DiskInfo> {
        self.check("disk_info")?;
        let mut info = self.inner.disk_info(ctx, options).await?;
        if let Some(tweak) = self.info_tweak.lock().clone() {
            tweak(&mut info);
        }
        Ok(info)
    }
    async fn ns_scanner(&self, ctx: &Ctx, cache: DataUsageCache, options: NSScannerOpts) -> Result<DataUsageCache> {
        self.check("ns_scanner")?;
        self.inner.ns_scanner(ctx, cache, options).await
    }
    async fn make_vol(&self, ctx: &Ctx, volume: String) -> Result<()> {
        self.check("make_vol")?;
        self.inner.make_vol(ctx, volume).await
    }
    async fn make_vol_bulk(&self, ctx: &Ctx, volumes: Vec<String>) -> Result<()> {
        self.check("make_vol_bulk")?;
        self.inner.make_vol_bulk(ctx, volumes).await
    }
    async fn list_vols(&self, ctx: &Ctx) -> Result<Vec<VolInfo>> {
        self.check("list_vols")?;
        self.inner.list_vols(ctx).await
    }
    async fn stat_vol(&self, ctx: &Ctx, volume: String) -> Result<VolInfo> {
        self.check("stat_vol")?;
        self.inner.stat_vol(ctx, volume).await
    }
    async fn delete_vol(&self, ctx: &Ctx, volume: String, force_delete: bool) -> Result<()> {
        self.check("delete_vol")?;
        self.inner.delete_vol(ctx, volume, force_delete).await
    }
    async fn walk_dir(&self, ctx: &Ctx, options: WalkDirOptions, wr: &mut (dyn AsyncWrite + Unpin + Send)) -> Result<()> {
        self.check("walk_dir")?;
        self.inner.walk_dir(ctx, options, wr).await
    }
    async fn delete_version(&self, ctx: &Ctx, path: StoragePath, file_info: FileInfo, del: DeleteVersionOpts) -> Result<()> {
        self.check("delete_version")?;
        self.inner.delete_version(ctx, path, file_info, del).await
    }
    async fn delete_versions(&self, ctx: &Ctx, volume: String, versions: Vec<FileInfoVersions>, options: DeleteOptions) -> Vec<Option<anyhow::Error>> {
        if let Err(error) = self.check("delete_versions") {
            let message = error.to_string();
            return versions.iter().map(|_| Some(anyhow::anyhow!(message.clone()))).collect();
        }
        self.inner.delete_versions(ctx, volume, versions, options).await
    }
    async fn delete_bulk(&self, ctx: &Ctx, volume: String, paths: Vec<String>) -> Result<()> {
        self.check("delete_bulk")?;
        self.inner.delete_bulk(ctx, volume, paths).await
    }
    async fn write_metadata(&self, ctx: &Ctx, origvolume: String, path: StoragePath, file_info: FileInfo) -> Result<()> {
        self.check("write_metadata")?;
        self.inner.write_metadata(ctx, origvolume, path, file_info).await
    }
    async fn update_metadata(&self, ctx: &Ctx, path: StoragePath, file_info: FileInfo, options: UpdateMetadataOpts) -> Result<()> {
        self.check("update_metadata")?;
        self.inner.update_metadata(ctx, path, file_info, options).await
    }
    async fn read_version(&self, ctx: &Ctx, loc: VersionLoc, options: ReadOptions) -> Result<FileInfo> {
        self.check("read_version")?;
        self.inner.read_version(ctx, loc, options).await
    }
    async fn read_xl(&self, ctx: &Ctx, volume: String, path: String, read_data: bool) -> Result<RawFileInfo> {
        self.check("read_xl")?;
        self.inner.read_xl(ctx, volume, path, read_data).await
    }
    async fn rename_data(&self, ctx: &Ctx, mv: RenameMove, file_info: FileInfo, options: RenameOptions) -> Result<RenameDataResp> {
        self.check("rename_data")?;
        self.inner.rename_data(ctx, mv, file_info, options).await
    }
    async fn list_dir(&self, ctx: &Ctx, origvolume: String, directory: StoragePath, count: isize) -> Result<Vec<String>> {
        self.check("list_dir")?;
        self.inner.list_dir(ctx, origvolume, directory, count).await
    }
    async fn read_file(&self, ctx: &Ctx, path: StoragePath, destination: FileSlice<'_>, verifier: Option<&mut BitrotVerifier>) -> Result<i64> {
        self.check("read_file")?;
        self.inner.read_file(ctx, path, destination, verifier).await
    }
    async fn append_file(&self, ctx: &Ctx, volume: String, path: String, buffer: Vec<u8>) -> Result<()> {
        self.check("append_file")?;
        self.inner.append_file(ctx, volume, path, buffer).await
    }
    async fn create_file(&self, ctx: &Ctx, origvolume: String, path: StoragePath, source: FileSource<'_>) -> Result<()> {
        self.check("create_file")?;
        self.inner.create_file(ctx, origvolume, path, source).await
    }
    async fn read_file_stream(&self, ctx: &Ctx, path: StoragePath, offset: i64, length: i64) -> Result<Box<dyn AsyncRead + Unpin + Send>> {
        self.check("read_file_stream")?;
        self.inner.read_file_stream(ctx, path, offset, length).await
    }
    async fn rename_file(&self, ctx: &Ctx, mv: RenameMove) -> Result<()> {
        self.check("rename_file")?;
        self.inner.rename_file(ctx, mv).await
    }
    async fn rename_part(&self, ctx: &Ctx, mv: RenameMove, metadata: Vec<u8>, skip_parent: String) -> Result<()> {
        self.check("rename_part")?;
        self.inner.rename_part(ctx, mv, metadata, skip_parent).await
    }
    async fn check_parts(&self, ctx: &Ctx, volume: String, path: String, file_info: FileInfo) -> Result<Box<CheckPartsResp>> {
        self.check("check_parts")?;
        self.inner.check_parts(ctx, volume, path, file_info).await
    }
    async fn delete(&self, ctx: &Ctx, volume: String, path: String, options: DeleteOptions) -> Result<()> {
        self.check("delete")?;
        self.inner.delete(ctx, volume, path, options).await
    }
    async fn verify_file(&self, ctx: &Ctx, volume: String, path: String, file_info: FileInfo) -> Result<Box<CheckPartsResp>> {
        self.check("verify_file")?;
        self.inner.verify_file(ctx, volume, path, file_info).await
    }
    async fn stat_info_file(&self, ctx: &Ctx, volume: String, path: String, glob: bool) -> Result<Vec<StatInfo>> {
        self.check("stat_info_file")?;
        self.inner.stat_info_file(ctx, volume, path, glob).await
    }
    async fn read_parts(&self, ctx: &Ctx, bucket: String, part_meta_paths: Vec<String>) -> Result<Vec<Option<Box<ObjectPartInfo>>>> {
        self.check("read_parts")?;
        self.inner.read_parts(ctx, bucket, part_meta_paths).await
    }
    async fn clean_abandoned_data(&self, ctx: &Ctx, volume: String, path: String) -> Result<()> {
        self.check("clean_abandoned_data")?;
        self.inner.clean_abandoned_data(ctx, volume, path).await
    }
    async fn write_all(&self, ctx: &Ctx, volume: String, path: String, bytes: Vec<u8>) -> Result<()> {
        self.check("write_all")?;
        self.inner.write_all(ctx, volume, path, bytes).await
    }
    async fn read_all(&self, ctx: &Ctx, volume: String, path: String) -> Result<Vec<u8>> {
        self.check("read_all")?;
        self.inner.read_all(ctx, volume, path).await
    }
}
