use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::HealingTracker;
use s3lite_ports::ports::storage::{
    DeleteVersionOpts, FileSlice, FileSource, NSScannerOpts, RenameMove, StorageAPI, StoragePath,
    VersionLoc,
};
use s3lite_types::cmd::{
    CHECK_PART_FILE_CORRUPT, CheckPartsResp, DeleteOptions, DiskInfo, DiskInfoOptions, Endpoint,
    FileInfo, FileInfoVersions, ObjectPartInfo, RawFileInfo, RenameDataResp, RenameOptions,
    StatInfo, UpdateMetadataOpts, VolInfo,
};
use s3lite_types::reloc::erasure::{BitrotVerifier, WalkDirOptions};
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_types::reloc::xl_consts::ReadOptions;
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncWrite};
use crate::drive_faults::result::Result;
use crate::drive_faults::Op;
use crate::drive_faults::DriveFaults;

/// A drive of the server with the faults of its [`DriveFaults`].
pub(crate) struct FaultyDrive {
    pub inner: Arc<dyn StorageAPI>,
    pub index: usize,
    pub faults: Arc<DriveFaults>,
}

impl FaultyDrive {
/// Runs the call unless a rule refuses it; a rule that applies first runs it and discards its result.
    async fn guarded<Value, Call>(&self, op: Op, call: Call) -> Result<Value>
    where
        Call: std::future::Future<Output = Result<Value>>,
    {
        let Some(rule) = self.faults.fire(self.index, op) else { return call.await };
        if rule.after_call {
            let answer = call.await;
            futures::future::OptionFuture::from(rule.hook.as_ref().map(|hook| hook(self.inner.clone()))).await;
            return answer;
        }
        futures::future::OptionFuture::from(rule.hook.as_ref().map(|hook| hook(self.inner.clone()))).await;
        if !rule.refuses {
            return call.await;
        }
        if rule.apply_first {
            let _ = call.await;
        }
        Err(anyhow::Error::new(rule.error))
    }
}

#[async_trait]
impl StorageAPI for FaultyDrive {
    fn string(&self) -> String {
        self.inner.string()
    }
    fn is_online(&self) -> bool {
        self.inner.is_online()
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
        self.inner.get_disk_id()
    }
    fn set_disk_id(&self, id: &str) {
        self.inner.set_disk_id(id)
    }
    fn healing(&self) -> Option<HealingTracker> {
        self.inner.healing()
    }
    fn get_disk_loc(&self) -> (isize, isize, isize) {
        self.inner.get_disk_loc()
    }
    fn waiting_calls(&self) -> u32 {
        self.inner.waiting_calls()
    }
    async fn disk_info(&self, ctx: &Ctx, options: DiskInfoOptions) -> Result<DiskInfo> {
        self.guarded(Op::DiskInfo, self.inner.disk_info(ctx, options)).await
    }
    async fn ns_scanner(&self, ctx: &Ctx, cache: DataUsageCache, options: NSScannerOpts) -> Result<DataUsageCache> {
        self.inner.ns_scanner(ctx, cache, options).await
    }
    async fn make_vol(&self, ctx: &Ctx, volume: String) -> Result<()> {
        self.inner.make_vol(ctx, volume).await
    }
    async fn make_vol_bulk(&self, ctx: &Ctx, volumes: Vec<String>) -> Result<()> {
        self.inner.make_vol_bulk(ctx, volumes).await
    }
    async fn list_vols(&self, ctx: &Ctx) -> Result<Vec<VolInfo>> {
        self.inner.list_vols(ctx).await
    }
    async fn stat_vol(&self, ctx: &Ctx, volume: String) -> Result<VolInfo> {
        self.inner.stat_vol(ctx, volume).await
    }
    async fn delete_vol(&self, ctx: &Ctx, volume: String, force_delete: bool) -> Result<()> {
        self.inner.delete_vol(ctx, volume, force_delete).await
    }
    async fn walk_dir(&self, ctx: &Ctx, options: WalkDirOptions, wr: &mut (dyn AsyncWrite + Unpin + Send)) -> Result<()> {
        self.guarded(Op::WalkDir, self.inner.walk_dir(ctx, options, wr)).await
    }
    async fn delete_version(&self, ctx: &Ctx, path: StoragePath, file_info: FileInfo, del: DeleteVersionOpts) -> Result<()> {
        self.guarded(Op::DeleteVersion, self.inner.delete_version(ctx, path, file_info, del)).await
    }
    async fn delete_versions(&self, ctx: &Ctx, volume: String, versions: Vec<FileInfoVersions>, options: DeleteOptions) -> Vec<Option<anyhow::Error>> {
        self.inner.delete_versions(ctx, volume, versions, options).await
    }
    async fn delete_bulk(&self, ctx: &Ctx, volume: String, paths: Vec<String>) -> Result<()> {
        self.guarded(Op::DeleteBulk, self.inner.delete_bulk(ctx, volume, paths)).await
    }
    async fn write_metadata(&self, ctx: &Ctx, origvolume: String, path: StoragePath, file_info: FileInfo) -> Result<()> {
        self.guarded(Op::WriteMetadata, self.inner.write_metadata(ctx, origvolume, path, file_info)).await
    }
    async fn update_metadata(&self, ctx: &Ctx, path: StoragePath, file_info: FileInfo, options: UpdateMetadataOpts) -> Result<()> {
        self.guarded(Op::UpdateMetadata, self.inner.update_metadata(ctx, path, file_info, options)).await
    }
    async fn read_version(&self, ctx: &Ctx, loc: VersionLoc, options: ReadOptions) -> Result<FileInfo> {
        self.guarded(Op::ReadVersion, self.inner.read_version(ctx, loc, options)).await
    }
    async fn read_xl(&self, ctx: &Ctx, volume: String, path: String, read_data: bool) -> Result<RawFileInfo> {
        self.guarded(Op::ReadXl, self.inner.read_xl(ctx, volume, path, read_data)).await
    }
    async fn rename_data(&self, ctx: &Ctx, mv: RenameMove, file_info: FileInfo, options: RenameOptions) -> Result<RenameDataResp> {
        self.guarded(Op::RenameData, self.inner.rename_data(ctx, mv, file_info, options)).await
    }
    async fn list_dir(&self, ctx: &Ctx, origvolume: String, directory: StoragePath, count: isize) -> Result<Vec<String>> {
        self.guarded(Op::ListDir, self.inner.list_dir(ctx, origvolume, directory, count)).await
    }
    async fn read_file(&self, ctx: &Ctx, path: StoragePath, destination: FileSlice<'_>, verifier: Option<&mut BitrotVerifier>) -> Result<i64> {
        self.guarded(Op::ReadFile, self.inner.read_file(ctx, path, destination, verifier)).await
    }
    async fn append_file(&self, ctx: &Ctx, volume: String, path: String, buffer: Vec<u8>) -> Result<()> {
        self.guarded(Op::AppendFile, self.inner.append_file(ctx, volume, path, buffer)).await
    }
    async fn create_file(&self, ctx: &Ctx, origvolume: String, path: StoragePath, source: FileSource<'_>) -> Result<()> {
        self.guarded(Op::CreateFile, self.inner.create_file(ctx, origvolume, path, source)).await
    }
    async fn read_file_stream(&self, ctx: &Ctx, path: StoragePath, offset: i64, length: i64) -> Result<Box<dyn AsyncRead + Unpin + Send>> {
        self.guarded(Op::ReadFileStream, self.inner.read_file_stream(ctx, path, offset, length)).await
    }
    async fn rename_file(&self, ctx: &Ctx, mv: RenameMove) -> Result<()> {
        self.guarded(Op::RenameFile, self.inner.rename_file(ctx, mv)).await
    }
    async fn rename_part(&self, ctx: &Ctx, mv: RenameMove, metadata: Vec<u8>, skip_parent: String) -> Result<()> {
        self.inner.rename_part(ctx, mv, metadata, skip_parent).await
    }
    async fn check_parts(&self, ctx: &Ctx, volume: String, path: String, file_info: FileInfo) -> Result<Box<CheckPartsResp>> {
        let mut response = self.guarded(Op::CheckParts, self.inner.check_parts(ctx, volume, path, file_info)).await?;
        if self.faults.fire(self.index, Op::CheckPartsCorrupt).is_some() {
            response.results.iter_mut().for_each(|result| *result = CHECK_PART_FILE_CORRUPT);
        }
        Ok(response)
    }
    async fn delete(&self, ctx: &Ctx, volume: String, path: String, options: DeleteOptions) -> Result<()> {
        self.guarded(Op::Delete, self.inner.delete(ctx, volume, path, options)).await
    }
    async fn verify_file(&self, ctx: &Ctx, volume: String, path: String, file_info: FileInfo) -> Result<Box<CheckPartsResp>> {
        self.inner.verify_file(ctx, volume, path, file_info).await
    }
    async fn stat_info_file(&self, ctx: &Ctx, volume: String, path: String, glob: bool) -> Result<Vec<StatInfo>> {
        self.inner.stat_info_file(ctx, volume, path, glob).await
    }
    async fn read_parts(&self, ctx: &Ctx, bucket: String, part_meta_paths: Vec<String>) -> Result<Vec<Option<Box<ObjectPartInfo>>>> {
        self.inner.read_parts(ctx, bucket, part_meta_paths).await
    }
    async fn clean_abandoned_data(&self, ctx: &Ctx, volume: String, path: String) -> Result<()> {
        self.inner.clean_abandoned_data(ctx, volume, path).await
    }
    async fn write_all(&self, ctx: &Ctx, volume: String, path: String, bytes: Vec<u8>) -> Result<()> {
        self.guarded(Op::WriteAll, self.inner.write_all(ctx, volume, path, bytes)).await
    }
    async fn read_all(&self, ctx: &Ctx, volume: String, path: String) -> Result<Vec<u8>> {
        self.guarded(Op::ReadAll, self.inner.read_all(ctx, volume, path)).await
    }
}
