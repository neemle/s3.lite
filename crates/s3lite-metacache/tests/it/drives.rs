//! A scripted drive for the raw multi-drive listing: it answers `walk_dir` with a prepared metacache stream and then with
//! a prepared outcome (success, an error, or never finishing). Everything else of the drive interface is not part of this
//! double and answers with an error that names the call.
#![allow(dead_code)]
use anyhow::anyhow;
use crate::common::{ctx, raw_stream, s2_of, write_stream};
use s3lite_metacache::cmd::MetaCacheEntry;
use s3lite_ports::ports::storage::{
    DeleteVersionOpts, FileSlice, FileSource, NSScannerOpts, RenameMove, StorageAPI, StoragePath,
    VersionLoc,
};
use s3lite_types::cmd::endpoint;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::cmd::{
    CheckPartsResp, DeleteOptions, DiskInfo, DiskInfoOptions, Endpoint, FileInfo, FileInfoVersions, ObjectPartInfo, RawFileInfo,
    RenameDataResp, RenameOptions, StatInfo, UpdateMetadataOpts, VolInfo,
};
use s3lite_types::reloc::erasure::{BitrotVerifier, WalkDirOptions};
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_types::reloc::xl_consts::ReadOptions;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};

type OutcomeFn = Box<dyn Fn() -> Option<anyhow::Error> + Send + Sync>;

pub struct ScriptedDrive {
    name: String,
    online: bool,
    stream: Vec<u8>,
    outcome: OutcomeFn,
    hangs: bool,
    requests: Mutex<Vec<WalkDirOptions>>,
    walked: AtomicBool,
}

impl ScriptedDrive {
    fn new(name: &str, stream: Vec<u8>, outcome: OutcomeFn) -> Self {
        ScriptedDrive { name: name.to_string(), online: true, stream, outcome, hangs: false, requests: Mutex::new(Vec::new()), walked: AtomicBool::new(false) }
    }

    /// A drive that lists `entries` completely and succeeds.
    pub async fn listing(name: &str, entries: Vec<MetaCacheEntry>) -> Arc<Self> {
        Arc::new(Self::new(name, write_stream(entries).await, Box::new(|| None)))
    }

    /// A drive that fails at once with the storage error `make` builds.
    pub fn failing(name: &str, make: fn() -> StorageError) -> Arc<Self> {
        Arc::new(Self::new(name, Vec::new(), Box::new(move || Some(anyhow::Error::new(make())))))
    }

    /// A drive that fails at once with an error that is not a storage error.
    pub fn broken(name: &str, message: &'static str) -> Arc<Self> {
        Arc::new(Self::new(name, Vec::new(), Box::new(move || Some(anyhow::anyhow!(message)))))
    }

    /// A drive that lists `entries` but dies before the end of its stream, with a storage error.
    pub fn cut_short(name: &str, entries: &[(&str, &[u8])], make: fn() -> StorageError) -> Arc<Self> {
        let stream = s2_of(&raw_stream(entries, false));
        Arc::new(Self::new(name, stream, Box::new(move || Some(anyhow::Error::new(make())))))
    }

    /// A drive that never answers, until the walk is canceled.
    pub fn hanging(name: &str) -> Arc<Self> {
        let mut drive = Self::new(name, Vec::new(), Box::new(|| None));
        drive.hangs = true;
        Arc::new(drive)
    }

    /// The same drive but not online (a fallback candidate that is skipped).
    pub fn offline(self: Arc<Self>) -> Arc<Self> {
        let mut drive = Arc::into_inner(self).expect("not shared yet");
        drive.online = false;
        Arc::new(drive)
    }

    /// The walk requests this drive received.
    pub fn requests(&self) -> Vec<WalkDirOptions> {
        self.requests.lock().unwrap().clone()
    }

    pub fn was_walked(&self) -> bool {
        self.walked.load(Ordering::SeqCst)
    }
}

pub fn as_drive(drive: &Arc<ScriptedDrive>) -> Option<Arc<dyn StorageAPI>> {
    Some(drive.clone())
}

fn unsupported<T>(call: &str) -> anyhow::Result<T> {
    Err(anyhow::anyhow!("scripted drive: {call} is not part of this double"))
}

#[async_trait]
impl StorageAPI for ScriptedDrive {
    fn string(&self) -> String {
        self.name.clone()
    }
    fn is_online(&self) -> bool {
        self.online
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
        Endpoint::default()
    }
    fn close(&self) -> anyhow::Result<()> {
        Ok(())
    }
    fn get_disk_id(&self) -> anyhow::Result<String> {
        Ok(self.name.clone())
    }
    fn set_disk_id(&self, _id: &str) {}
    fn healing(&self) -> Option<s3lite_ports::cmd::healing_tracker::HealingTracker> {
        None
    }
    fn get_disk_loc(&self) -> (isize, isize, isize) {
        (0, 0, 0)
    }

    async fn walk_dir(&self, ctx: &Ctx, options: WalkDirOptions, wr: &mut (dyn AsyncWrite + Unpin + Send)) -> anyhow::Result<()> {
        self.walked.store(true, Ordering::SeqCst);
        self.requests.lock().unwrap().push(options);
        if self.hangs {
            ctx.cancelled().await;
            return Err(anyhow::anyhow!("walk canceled"));
        }
        wr.write_all(&self.stream).await?;
        match (self.outcome)() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    async fn disk_info(&self, _ctx: &Ctx, _options: DiskInfoOptions) -> anyhow::Result<DiskInfo> {
        unsupported("disk_info")
    }
    async fn ns_scanner(&self, _ctx: &Ctx, _cache: DataUsageCache, _options: NSScannerOpts) -> anyhow::Result<DataUsageCache> {
        unsupported("ns_scanner")
    }
    async fn make_vol(&self, _ctx: &Ctx, _volume: String) -> anyhow::Result<()> {
        unsupported("make_vol")
    }
    async fn make_vol_bulk(&self, _ctx: &Ctx, _volumes: Vec<String>) -> anyhow::Result<()> {
        unsupported("make_vol_bulk")
    }
    async fn list_vols(&self, _ctx: &Ctx) -> anyhow::Result<Vec<VolInfo>> {
        unsupported("list_vols")
    }
    async fn stat_vol(&self, _ctx: &Ctx, _volume: String) -> anyhow::Result<VolInfo> {
        unsupported("stat_vol")
    }
    async fn delete_vol(&self, _ctx: &Ctx, _volume: String, _force_delete: bool) -> anyhow::Result<()> {
        unsupported("delete_vol")
    }
    async fn delete_version(&self, _ctx: &Ctx, _path: StoragePath, _file_info: FileInfo, _del: DeleteVersionOpts) -> anyhow::Result<()> {
        unsupported("delete_version")
    }
    async fn delete_versions(&self, _ctx: &Ctx, _volume: String, versions: Vec<FileInfoVersions>, _options: DeleteOptions) -> Vec<Option<anyhow::Error>> {
        versions.iter().map(|_| Some(anyhow::anyhow!("scripted drive: delete_versions is not part of this double"))).collect()
    }
    async fn delete_bulk(&self, _ctx: &Ctx, _volume: String, _paths: Vec<String>) -> anyhow::Result<()> {
        unsupported("delete_bulk")
    }
    async fn write_metadata(&self, _ctx: &Ctx, _origvolume: String, _path: StoragePath, _file_info: FileInfo) -> anyhow::Result<()> {
        unsupported("write_metadata")
    }
    async fn update_metadata(&self, _ctx: &Ctx, _path: StoragePath, _file_info: FileInfo, _options: UpdateMetadataOpts) -> anyhow::Result<()> {
        unsupported("update_metadata")
    }
    async fn read_version(&self, _ctx: &Ctx, _loc: VersionLoc, _options: ReadOptions) -> anyhow::Result<FileInfo> {
        unsupported("read_version")
    }
    async fn read_xl(&self, _ctx: &Ctx, _volume: String, _path: String, _read_data: bool) -> anyhow::Result<RawFileInfo> {
        unsupported("read_xl")
    }
    async fn rename_data(&self, _ctx: &Ctx, _mv: RenameMove, _file_info: FileInfo, _options: RenameOptions) -> anyhow::Result<RenameDataResp> {
        unsupported("rename_data")
    }
    async fn list_dir(&self, _ctx: &Ctx, _origvolume: String, _directory: StoragePath, _count: isize) -> anyhow::Result<Vec<String>> {
        unsupported("list_dir")
    }
    async fn read_file(&self, _ctx: &Ctx, _path: StoragePath, _destination: FileSlice<'_>, _verifier: Option<&mut BitrotVerifier>) -> anyhow::Result<i64> {
        unsupported("read_file")
    }
    async fn append_file(&self, _ctx: &Ctx, _volume: String, _path: String, _buffer: Vec<u8>) -> anyhow::Result<()> {
        unsupported("append_file")
    }
    async fn create_file(&self, _ctx: &Ctx, _origvolume: String, _path: StoragePath, _source: FileSource<'_>) -> anyhow::Result<()> {
        unsupported("create_file")
    }
    async fn read_file_stream(&self, _ctx: &Ctx, _path: StoragePath, _offset: i64, _length: i64) -> anyhow::Result<Box<dyn AsyncRead + Unpin + Send>> {
        unsupported("read_file_stream")
    }
    async fn rename_file(&self, _ctx: &Ctx, _mv: RenameMove) -> anyhow::Result<()> {
        unsupported("rename_file")
    }
    async fn rename_part(&self, _ctx: &Ctx, _mv: RenameMove, _metadata: Vec<u8>, _skip_parent: String) -> anyhow::Result<()> {
        unsupported("rename_part")
    }
    async fn check_parts(&self, _ctx: &Ctx, _volume: String, _path: String, _file_info: FileInfo) -> anyhow::Result<Box<CheckPartsResp>> {
        unsupported("check_parts")
    }
    async fn delete(&self, _ctx: &Ctx, _volume: String, _path: String, _options: DeleteOptions) -> anyhow::Result<()> {
        unsupported("delete")
    }
    async fn verify_file(&self, _ctx: &Ctx, _volume: String, _path: String, _file_info: FileInfo) -> anyhow::Result<Box<CheckPartsResp>> {
        unsupported("verify_file")
    }
    async fn stat_info_file(&self, _ctx: &Ctx, _volume: String, _path: String, _glob: bool) -> anyhow::Result<Vec<StatInfo>> {
        unsupported("stat_info_file")
    }
    async fn read_parts(&self, _ctx: &Ctx, _bucket: String, _part_meta_paths: Vec<String>) -> anyhow::Result<Vec<Option<Box<ObjectPartInfo>>>> {
        unsupported("read_parts")
    }
    async fn clean_abandoned_data(&self, _ctx: &Ctx, _volume: String, _path: String) -> anyhow::Result<()> {
        unsupported("clean_abandoned_data")
    }
    async fn write_all(&self, _ctx: &Ctx, _volume: String, _path: String, _bytes: Vec<u8>) -> anyhow::Result<()> {
        unsupported("write_all")
    }
    async fn read_all(&self, _ctx: &Ctx, _volume: String, _path: String) -> anyhow::Result<Vec<u8>> {
        unsupported("read_all")
    }
}
