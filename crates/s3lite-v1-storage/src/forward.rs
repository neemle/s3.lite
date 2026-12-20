//! The `StorageAPI` of the drive: ported calls answer here, the others go to the storage behind.

use crate::V1Storage;
use crate::errors::alive;
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::healing_tracker::HealingTracker;
use s3lite_ports::ports::storage::{
    DeleteVersionOpts, FileSlice, FileSource, NSScannerOpts, RenameMove, StorageAPI, StoragePath, VersionLoc,
};
use s3lite_time::Timestamp;
use s3lite_types::cmd::{
    CheckPartsResp, DeleteOptions, DiskInfo, DiskInfoOptions, Endpoint, FileInfo, FileInfoVersions, ObjectPartInfo,
    RawFileInfo, RenameDataResp, RenameOptions, StatInfo, UpdateMetadataOpts, VolInfo,
};
use s3lite_types::reloc::erasure::{BitrotVerifier, WalkDirOptions};
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_types::reloc::xl_consts::ReadOptions;
use tokio::io::{AsyncRead, AsyncWrite};

type Result<T> = anyhow::Result<T>;

#[async_trait]
impl StorageAPI for V1Storage {
    fn string(&self) -> String {
        self.rest.string()
    }
    fn is_online(&self) -> bool {
        self.rest.is_online()
    }
    fn last_conn(&self) -> Timestamp {
        self.rest.last_conn()
    }
    fn is_local(&self) -> bool {
        self.rest.is_local()
    }
    fn hostname(&self) -> String {
        self.rest.hostname()
    }
    fn endpoint(&self) -> Endpoint {
        self.rest.endpoint()
    }
    fn close(&self) -> Result<()> {
        self.rest.close()
    }
    fn get_disk_id(&self) -> Result<String> {
        self.rest.get_disk_id()
    }
    fn set_disk_id(&self, id: &str) {
        self.rest.set_disk_id(id);
    }
    fn healing(&self) -> Option<HealingTracker> {
        self.rest.healing()
    }
    fn get_disk_loc(&self) -> (isize, isize, isize) {
        self.rest.get_disk_loc()
    }
    fn waiting_calls(&self) -> u32 {
        self.rest.waiting_calls()
    }
    async fn disk_info(&self, ctx: &Ctx, options: DiskInfoOptions) -> Result<DiskInfo> {
        self.rest.disk_info(ctx, options).await
    }
    async fn ns_scanner(&self, ctx: &Ctx, cache: DataUsageCache, options: NSScannerOpts) -> Result<DataUsageCache> {
        self.rest.ns_scanner(ctx, cache, options).await
    }

    async fn make_vol(&self, ctx: &Ctx, volume: String) -> Result<()> {
        alive(ctx)?;
        self.make_volume(volume).await
    }
    async fn make_vol_bulk(&self, ctx: &Ctx, volumes: Vec<String>) -> Result<()> {
        alive(ctx)?;
        self.make_volumes(volumes).await
    }
    async fn list_vols(&self, ctx: &Ctx) -> Result<Vec<VolInfo>> {
        alive(ctx)?;
        self.list_volumes().await
    }
    async fn stat_vol(&self, ctx: &Ctx, volume: String) -> Result<VolInfo> {
        alive(ctx)?;
        self.stat_volume(volume).await
    }
    async fn delete_vol(&self, ctx: &Ctx, volume: String, force_delete: bool) -> Result<()> {
        alive(ctx)?;
        self.delete_volume(volume, force_delete).await
    }
    async fn read_all(&self, ctx: &Ctx, volume: String, path: String) -> Result<Vec<u8>> {
        alive(ctx)?;
        self.read_whole(volume, path).await
    }
    async fn write_all(&self, ctx: &Ctx, volume: String, path: String, bytes: Vec<u8>) -> Result<()> {
        alive(ctx)?;
        self.write_whole(volume, path, bytes).await
    }

    async fn walk_dir(&self, ctx: &Ctx, options: WalkDirOptions, wr: &mut (dyn AsyncWrite + Unpin + Send)) -> Result<()> {
        self.rest.walk_dir(ctx, options, wr).await
    }
    async fn delete_version(&self, ctx: &Ctx, path: StoragePath, file_info: FileInfo, del: DeleteVersionOpts) -> Result<()> {
        self.rest.delete_version(ctx, path, file_info, del).await
    }
    async fn delete_versions(
        &self,
        ctx: &Ctx,
        volume: String,
        versions: Vec<FileInfoVersions>,
        options: DeleteOptions,
    ) -> Vec<Option<anyhow::Error>> {
        self.rest.delete_versions(ctx, volume, versions, options).await
    }
    async fn delete_bulk(&self, ctx: &Ctx, volume: String, paths: Vec<String>) -> Result<()> {
        alive(ctx)?;
        self.remove_paths(volume, paths).await
    }
    async fn write_metadata(&self, ctx: &Ctx, origvolume: String, path: StoragePath, file_info: FileInfo) -> Result<()> {
        self.rest.write_metadata(ctx, origvolume, path, file_info).await
    }
    async fn update_metadata(&self, ctx: &Ctx, path: StoragePath, file_info: FileInfo, options: UpdateMetadataOpts) -> Result<()> {
        self.rest.update_metadata(ctx, path, file_info, options).await
    }
    async fn read_version(&self, ctx: &Ctx, loc: VersionLoc, options: ReadOptions) -> Result<FileInfo> {
        self.rest.read_version(ctx, loc, options).await
    }
    async fn read_xl(&self, ctx: &Ctx, volume: String, path: String, read_data: bool) -> Result<RawFileInfo> {
        self.rest.read_xl(ctx, volume, path, read_data).await
    }
    async fn rename_data(&self, ctx: &Ctx, mv: RenameMove, file_info: FileInfo, options: RenameOptions) -> Result<RenameDataResp> {
        self.rest.rename_data(ctx, mv, file_info, options).await
    }
    async fn list_dir(&self, ctx: &Ctx, origvolume: String, directory: StoragePath, count: isize) -> Result<Vec<String>> {
        alive(ctx)?;
        self.list_directory(origvolume, directory, count).await
    }
    async fn read_file(
        &self,
        ctx: &Ctx,
        path: StoragePath,
        destination: FileSlice<'_>,
        verifier: Option<&mut BitrotVerifier>,
    ) -> Result<i64> {
        match verifier {
            Some(verifier) => self.rest.read_file(ctx, path, destination, Some(verifier)).await,
            None => {
                alive(ctx)?;
                self.read_range(path, destination.offset, destination.buf).await
            }
        }
    }
    async fn append_file(&self, ctx: &Ctx, volume: String, path: String, buffer: Vec<u8>) -> Result<()> {
        alive(ctx)?;
        self.append_bytes(volume, path, buffer).await
    }
    async fn create_file(&self, ctx: &Ctx, origvolume: String, path: StoragePath, source: FileSource<'_>) -> Result<()> {
        alive(ctx)?;
        self.create_from(origvolume, path, source).await
    }
    async fn read_file_stream(
        &self,
        ctx: &Ctx,
        path: StoragePath,
        offset: i64,
        length: i64,
    ) -> Result<Box<dyn AsyncRead + Unpin + Send>> {
        alive(ctx)?;
        self.read_stream(path, offset, length).await
    }
    async fn rename_file(&self, ctx: &Ctx, mv: RenameMove) -> Result<()> {
        alive(ctx)?;
        self.move_file((mv.src.volume, mv.src.path), (mv.dst.volume, mv.dst.path)).await
    }
    async fn rename_part(&self, ctx: &Ctx, mv: RenameMove, metadata: Vec<u8>, skip_parent: String) -> Result<()> {
        alive(ctx)?;
        let _ = skip_parent;
        self.move_part((mv.src.volume, mv.src.path), (mv.dst.volume, mv.dst.path), metadata).await
    }
    async fn check_parts(&self, ctx: &Ctx, volume: String, path: String, file_info: FileInfo) -> Result<Box<CheckPartsResp>> {
        self.rest.check_parts(ctx, volume, path, file_info).await
    }
    async fn delete(&self, ctx: &Ctx, volume: String, path: String, options: DeleteOptions) -> Result<()> {
        alive(ctx)?;
        self.remove_path(volume, path, options).await
    }
    async fn verify_file(&self, ctx: &Ctx, volume: String, path: String, file_info: FileInfo) -> Result<Box<CheckPartsResp>> {
        self.rest.verify_file(ctx, volume, path, file_info).await
    }
    async fn stat_info_file(&self, ctx: &Ctx, volume: String, path: String, glob: bool) -> Result<Vec<StatInfo>> {
        alive(ctx)?;
        self.stat_names(volume, path, glob).await
    }
    async fn read_parts(&self, ctx: &Ctx, bucket: String, part_meta_paths: Vec<String>) -> Result<Vec<Option<Box<ObjectPartInfo>>>> {
        self.part_infos(ctx, bucket, part_meta_paths).await
    }
    async fn clean_abandoned_data(&self, ctx: &Ctx, volume: String, path: String) -> Result<()> {
        self.rest.clean_abandoned_data(ctx, volume, path).await
    }
}
