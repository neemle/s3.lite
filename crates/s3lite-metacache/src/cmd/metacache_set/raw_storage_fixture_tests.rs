#![allow(unused_variables)]
use crate::prelude::Result;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::healing_tracker::HealingTracker;
use s3lite_ports::ports::storage::{DeleteVersionOpts, FileSlice, FileSource, NSScannerOpts, RenameMove, StorageAPI, StoragePath, VersionLoc};
use s3lite_time::Timestamp;
use s3lite_types::cmd::{
    CheckPartsResp, DeleteOptions, DiskInfo, DiskInfoOptions, Endpoint, FileInfo, FileInfoVersions, ObjectPartInfo,
    RawFileInfo, RenameDataResp, RenameOptions, StatInfo, UpdateMetadataOpts, VolInfo,
};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::reloc::erasure::{BitrotVerifier, WalkDirOptions};
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_types::reloc::xl_consts::ReadOptions;
use std::sync::Mutex;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};

pub(super) enum WalkResult {
    Listing(Vec<u8>),
    StorageFailure(StorageError),
    WorkerFailure(&'static str),
}

pub(super) struct WalkDisk {
    pub name: &'static str,
    pub online: bool,
    pub result: WalkResult,
    pub requests: Mutex<Vec<WalkDirOptions>>,
}

impl WalkDisk {
    pub fn new(name: &'static str, result: WalkResult) -> Self {
        Self { name, online: true, result, requests: Mutex::new(Vec::new()) }
    }
}

#[async_trait::async_trait]
impl StorageAPI for WalkDisk {
    fn string(&self) -> String {
        self.name.into()
    }

    fn is_online(&self) -> bool {
        self.online
    }

    async fn walk_dir(&self, _ctx: &Ctx, options: WalkDirOptions, output: &mut (dyn AsyncWrite + Unpin + Send)) -> Result<()> {
        self.requests.lock().unwrap().push(options);
        match &self.result {
            WalkResult::Listing(bytes) => Ok(output.write_all(bytes).await?),
            WalkResult::StorageFailure(error) => Err((*error).into()),
            WalkResult::WorkerFailure(message) => Err(anyhow::anyhow!(*message)),
        }
    }

    // A raw listing may only inspect a drive or request a directory walk.
    fn last_conn(&self) -> Timestamp {
        panic!("the listing unexpectedly called last_conn")
    }

    fn is_local(&self) -> bool {
        panic!("the listing unexpectedly called is_local")
    }

    fn hostname(&self) -> String {
        panic!("the listing unexpectedly called hostname")
    }

    fn endpoint(&self) -> Endpoint {
        panic!("the listing unexpectedly called endpoint")
    }

    fn close(&self) -> Result<()> {
        panic!("the listing unexpectedly called close")
    }

    fn get_disk_id(&self) -> Result<String> {
        panic!("the listing unexpectedly called get_disk_id")
    }

    fn set_disk_id(&self, id: &str) {
        panic!("the listing unexpectedly called set_disk_id")
    }

    fn healing(&self) -> Option<HealingTracker> {
        panic!("the listing unexpectedly called healing")
    }

    async fn disk_info(&self, ctx: &Ctx, options: DiskInfoOptions) -> Result<DiskInfo> {
        panic!("the listing unexpectedly called disk_info")
    }

    async fn ns_scanner(&self, ctx: &Ctx, cache: DataUsageCache, options: NSScannerOpts) -> Result<DataUsageCache> {
        panic!("the listing unexpectedly called ns_scanner")
    }

    async fn make_vol(&self, ctx: &Ctx, volume: String) -> Result<()> {
        panic!("the listing unexpectedly called make_vol")
    }

    async fn make_vol_bulk(&self, ctx: &Ctx, volumes: Vec<String>) -> Result<()> {
        panic!("the listing unexpectedly called make_vol_bulk")
    }

    async fn list_vols(&self, ctx: &Ctx) -> Result<Vec<VolInfo>> {
        panic!("the listing unexpectedly called list_vols")
    }

    async fn stat_vol(&self, ctx: &Ctx, volume: String) -> Result<VolInfo> {
        panic!("the listing unexpectedly called stat_vol")
    }

    async fn delete_vol(&self, ctx: &Ctx, volume: String, force_delete: bool) -> Result<()> {
        panic!("the listing unexpectedly called delete_vol")
    }

    async fn delete_version(&self, ctx: &Ctx, path: StoragePath, file_info: FileInfo, del: DeleteVersionOpts) -> Result<()> {
        panic!("the listing unexpectedly called delete_version")
    }

    async fn delete_versions(
        &self,
        ctx: &Ctx,
        volume: String,
        versions: Vec<FileInfoVersions>,
        options: DeleteOptions,
    ) -> Vec<Option<anyhow::Error>> {
        panic!("the listing unexpectedly called delete_versions")
    }

    async fn delete_bulk(&self, ctx: &Ctx, volume: String, paths: Vec<String>) -> Result<()> {
        panic!("the listing unexpectedly called delete_bulk")
    }

    async fn write_metadata(&self, ctx: &Ctx, origvolume: String, path: StoragePath, file_info: FileInfo) -> Result<()> {
        panic!("the listing unexpectedly called write_metadata")
    }

    async fn update_metadata(&self, ctx: &Ctx, path: StoragePath, file_info: FileInfo, options: UpdateMetadataOpts)
        -> Result<()> {
        panic!("the listing unexpectedly called update_metadata")
    }

    async fn read_version(&self, ctx: &Ctx, loc: VersionLoc, options: ReadOptions) -> Result<FileInfo> {
        panic!("the listing unexpectedly called read_version")
    }

    async fn read_xl(&self, ctx: &Ctx, volume: String, path: String, read_data: bool) -> Result<RawFileInfo> {
        panic!("the listing unexpectedly called read_xl")
    }

    async fn rename_data(
        &self,
        ctx: &Ctx,
        mv: RenameMove,
        file_info: FileInfo,
        options: RenameOptions,
    ) -> Result<RenameDataResp> {
        panic!("the listing unexpectedly called rename_data")
    }

    async fn list_dir(&self, ctx: &Ctx, origvolume: String, directory: StoragePath, count: isize) -> Result<Vec<String>> {
        panic!("the listing unexpectedly called list_dir")
    }

    async fn read_file(
        &self,
        ctx: &Ctx,
        path: StoragePath,
        destination: FileSlice<'_>,
        verifier: Option<&mut BitrotVerifier>,
    ) -> Result<i64> {
        panic!("the listing unexpectedly called read_file")
    }

    async fn append_file(&self, ctx: &Ctx, volume: String, path: String, buffer: Vec<u8>) -> Result<()> {
        panic!("the listing unexpectedly called append_file")
    }

    async fn create_file(&self, ctx: &Ctx, origvolume: String, path: StoragePath, source: FileSource<'_>) -> Result<()> {
        panic!("the listing unexpectedly called create_file")
    }

    async fn read_file_stream(
        &self,
        ctx: &Ctx,
        path: StoragePath,
        offset: i64,
        length: i64,
    ) -> Result<Box<dyn AsyncRead + Unpin + Send>> {
        panic!("the listing unexpectedly called read_file_stream")
    }

    async fn rename_file(&self, ctx: &Ctx, mv: RenameMove) -> Result<()> {
        panic!("the listing unexpectedly called rename_file")
    }

    async fn rename_part(&self, ctx: &Ctx, mv: RenameMove, metadata: Vec<u8>, skip_parent: String) -> Result<()> {
        panic!("the listing unexpectedly called rename_part")
    }

    async fn check_parts(
        &self,
        ctx: &Ctx,
        volume: String,
        path: String,
        file_info: FileInfo,
    ) -> Result<Box<CheckPartsResp>> {
        panic!("the listing unexpectedly called check_parts")
    }

    async fn delete(&self, ctx: &Ctx, volume: String, path: String, options: DeleteOptions) -> Result<()> {
        panic!("the listing unexpectedly called delete")
    }

    async fn verify_file(
        &self,
        ctx: &Ctx,
        volume: String,
        path: String,
        file_info: FileInfo,
    ) -> Result<Box<CheckPartsResp>> {
        panic!("the listing unexpectedly called verify_file")
    }

    async fn stat_info_file(&self, ctx: &Ctx, volume: String, path: String, glob: bool) -> Result<Vec<StatInfo>> {
        panic!("the listing unexpectedly called stat_info_file")
    }

    async fn read_parts(
        &self,
        ctx: &Ctx,
        bucket: String,
        part_meta_paths: Vec<String>,
    ) -> Result<Vec<Option<Box<ObjectPartInfo>>>> {
        panic!("the listing unexpectedly called read_parts")
    }

    async fn clean_abandoned_data(&self, ctx: &Ctx, volume: String, path: String) -> Result<()> {
        panic!("the listing unexpectedly called clean_abandoned_data")
    }

    async fn write_all(&self, ctx: &Ctx, volume: String, path: String, bytes: Vec<u8>) -> Result<()> {
        panic!("the listing unexpectedly called write_all")
    }

    async fn read_all(&self, ctx: &Ctx, volume: String, path: String) -> Result<Vec<u8>> {
        panic!("the listing unexpectedly called read_all")
    }

    fn get_disk_loc(&self) -> (isize, isize, isize) {
        panic!("the listing unexpectedly called get_disk_loc")
    }
}
