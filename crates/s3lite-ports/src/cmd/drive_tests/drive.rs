use crate::cmd::HealingTracker;
use crate::ports::storage::*;
use crate::prelude::Result;
use parking_lot::Mutex;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{
    CheckPartsResp, DeleteOptions, DiskInfo, DiskInfoOptions, Endpoint, FileInfo, FileInfoVersions, ObjectPartInfo,
    RawFileInfo, RenameDataResp, RenameOptions, StatInfo, UpdateMetadataOpts, VolInfo,
};
use s3lite_types::reloc::erasure::{BitrotVerifier, WalkDirOptions};
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_types::reloc::xl_consts::ReadOptions;
use tokio::io::{AsyncRead, AsyncWrite};

/// A local drive that stores just the healing checkpoint exercised by the registry and healing tests.
pub(super) struct MemoryDrive {
    pub(super) endpoint: Endpoint,
    pub(super) id: Option<&'static str>,
    pub(super) checkpoint: Mutex<Option<Vec<u8>>>,
}

impl MemoryDrive {
    pub(super) fn new(path: &str, disk_idx: i64, id: Option<&'static str>) -> Self {
        Self {
            endpoint: Endpoint {
                url: s3lite_urlkit::URL { path: path.into(), ..Default::default() },
                is_local: true,
                disk_idx,
                ..Default::default()
            },
            id,
            checkpoint: Mutex::new(None),
        }
    }

    fn check_checkpoint_path(volume: &str, path: &str) {
        assert_eq!((volume, path), (".coverage.sys", "buckets/.healing.bin"));
    }
}

#[async_trait::async_trait]
impl StorageAPI for MemoryDrive {
    fn string(&self) -> String {
        self.endpoint.string()
    }

    fn is_online(&self) -> bool {
        panic!("unexpected drive command is_online")
    }

    fn last_conn(&self) -> Timestamp {
        panic!("unexpected drive command last_conn")
    }

    fn is_local(&self) -> bool {
        self.endpoint.is_local
    }

    fn hostname(&self) -> String {
        panic!("unexpected drive command hostname")
    }

    fn endpoint(&self) -> Endpoint {
        self.endpoint.clone()
    }

    fn close(&self) -> Result<()> {
        panic!("unexpected drive command close")
    }

    fn get_disk_id(&self) -> Result<String> {
        self.id.map(str::to_owned).ok_or_else(|| anyhow::anyhow!("drive format unavailable"))
    }

    fn set_disk_id(&self, _id: &str) {
        panic!("unexpected drive command set_disk_id")
    }

    fn healing(&self) -> Option<HealingTracker> {
        panic!("unexpected drive command healing")
    }

    async fn disk_info(&self, _ctx: &Ctx, _options: DiskInfoOptions) -> Result<DiskInfo> {
        panic!("unexpected drive command disk_info")
    }

    async fn ns_scanner(&self, _ctx: &Ctx, _cache: DataUsageCache, _options: NSScannerOpts) -> Result<DataUsageCache> {
        panic!("unexpected drive command ns_scanner")
    }

    async fn make_vol(&self, _ctx: &Ctx, _volume: String) -> Result<()> {
        panic!("unexpected drive command make_vol")
    }

    async fn make_vol_bulk(&self, _ctx: &Ctx, _volumes: Vec<String>) -> Result<()> {
        panic!("unexpected drive command make_vol_bulk")
    }

    async fn list_vols(&self, _ctx: &Ctx) -> Result<Vec<VolInfo>> {
        panic!("unexpected drive command list_vols")
    }

    async fn stat_vol(&self, _ctx: &Ctx, _volume: String) -> Result<VolInfo> {
        panic!("unexpected drive command stat_vol")
    }

    async fn delete_vol(&self, _ctx: &Ctx, _volume: String, _force_delete: bool) -> Result<()> {
        panic!("unexpected drive command delete_vol")
    }

    async fn walk_dir(
        &self,
        _ctx: &Ctx,
        _options: WalkDirOptions,
        _wr: &mut (dyn AsyncWrite + Unpin + Send),
    ) -> Result<()> {
        panic!("unexpected drive command walk_dir")
    }

    async fn delete_version(
        &self,
        _ctx: &Ctx,
        _path: StoragePath,
        _file_info: FileInfo,
        _del: DeleteVersionOpts,
    ) -> Result<()> {
        panic!("unexpected drive command delete_version")
    }

    async fn delete_versions(
        &self,
        _ctx: &Ctx,
        _volume: String,
        _versions: Vec<FileInfoVersions>,
        _options: DeleteOptions,
    ) -> Vec<Option<anyhow::Error>> {
        panic!("unexpected drive command delete_versions")
    }

    async fn delete_bulk(&self, _ctx: &Ctx, _volume: String, _paths: Vec<String>) -> Result<()> {
        panic!("unexpected drive command delete_bulk")
    }

    async fn write_metadata(
        &self,
        _ctx: &Ctx,
        _origvolume: String,
        _path: StoragePath,
        _file_info: FileInfo,
    ) -> Result<()> {
        panic!("unexpected drive command write_metadata")
    }

    async fn update_metadata(
        &self,
        _ctx: &Ctx,
        _path: StoragePath,
        _file_info: FileInfo,
        _options: UpdateMetadataOpts,
    ) -> Result<()> {
        panic!("unexpected drive command update_metadata")
    }

    async fn read_version(&self, _ctx: &Ctx, _loc: VersionLoc, _options: ReadOptions) -> Result<FileInfo> {
        panic!("unexpected drive command read_version")
    }

    async fn read_xl(&self, _ctx: &Ctx, _volume: String, _path: String, _read_data: bool) -> Result<RawFileInfo> {
        panic!("unexpected drive command read_xl")
    }

    async fn rename_data(
        &self,
        _ctx: &Ctx,
        _mv: RenameMove,
        _file_info: FileInfo,
        _options: RenameOptions,
    ) -> Result<RenameDataResp> {
        panic!("unexpected drive command rename_data")
    }

    async fn list_dir(
        &self,
        _ctx: &Ctx,
        _origvolume: String,
        _directory: StoragePath,
        _count: isize,
    ) -> Result<Vec<String>> {
        panic!("unexpected drive command list_dir")
    }

    async fn read_file(
        &self,
        _ctx: &Ctx,
        _path: StoragePath,
        _destination: FileSlice<'_>,
        _verifier: Option<&mut BitrotVerifier>,
    ) -> Result<i64> {
        panic!("unexpected drive command read_file")
    }

    async fn append_file(&self, _ctx: &Ctx, _volume: String, _path: String, _buffer: Vec<u8>) -> Result<()> {
        panic!("unexpected drive command append_file")
    }

    async fn create_file(
        &self,
        _ctx: &Ctx,
        _origvolume: String,
        _path: StoragePath,
        _source: FileSource<'_>,
    ) -> Result<()> {
        panic!("unexpected drive command create_file")
    }

    async fn read_file_stream(
        &self,
        _ctx: &Ctx,
        _path: StoragePath,
        _offset: i64,
        _length: i64,
    ) -> Result<Box<dyn AsyncRead + Unpin + Send>> {
        panic!("unexpected drive command read_file_stream")
    }

    async fn rename_file(&self, _ctx: &Ctx, _mv: RenameMove) -> Result<()> {
        panic!("unexpected drive command rename_file")
    }

    async fn rename_part(&self, _ctx: &Ctx, _mv: RenameMove, _metadata: Vec<u8>, _skip_parent: String) -> Result<()> {
        panic!("unexpected drive command rename_part")
    }

    async fn check_parts(
        &self,
        _ctx: &Ctx,
        _volume: String,
        _path: String,
        _file_info: FileInfo,
    ) -> Result<Box<CheckPartsResp>> {
        panic!("unexpected drive command check_parts")
    }

    async fn delete(&self, _ctx: &Ctx, volume: String, path: String, options: DeleteOptions) -> Result<()> {
        Self::check_checkpoint_path(&volume, &path);
        assert!(!options.recursive && !options.immediate);
        self.checkpoint.lock().take();
        Ok(())
    }

    async fn verify_file(
        &self,
        _ctx: &Ctx,
        _volume: String,
        _path: String,
        _file_info: FileInfo,
    ) -> Result<Box<CheckPartsResp>> {
        panic!("unexpected drive command verify_file")
    }

    async fn stat_info_file(&self, _ctx: &Ctx, _volume: String, _path: String, _glob: bool) -> Result<Vec<StatInfo>> {
        panic!("unexpected drive command stat_info_file")
    }

    async fn read_parts(
        &self,
        _ctx: &Ctx,
        _bucket: String,
        _part_meta_paths: Vec<String>,
    ) -> Result<Vec<Option<Box<ObjectPartInfo>>>> {
        panic!("unexpected drive command read_parts")
    }

    async fn clean_abandoned_data(&self, _ctx: &Ctx, _volume: String, _path: String) -> Result<()> {
        panic!("unexpected drive command clean_abandoned_data")
    }

    async fn write_all(&self, _ctx: &Ctx, _volume: String, _path: String, _bytes: Vec<u8>) -> Result<()> {
        panic!("unexpected drive command write_all")
    }

    async fn read_all(&self, _ctx: &Ctx, volume: String, path: String) -> Result<Vec<u8>> {
        Self::check_checkpoint_path(&volume, &path);
        self.checkpoint.lock().clone().ok_or_else(|| anyhow::anyhow!("checkpoint missing"))
    }

    fn get_disk_loc(&self) -> (isize, isize, isize) {
        (self.endpoint.pool_idx as isize, self.endpoint.set_idx as isize, self.endpoint.disk_idx as isize)
    }
}
