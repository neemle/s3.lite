use anyhow::Result;
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::healing_tracker::HealingTracker;
use s3lite_ports::ports::storage::{
    DeleteVersionOpts, FileSlice, FileSource, NSScannerOpts, RenameMove, StorageAPI, StoragePath, VersionLoc,
};
use s3lite_time::Timestamp;
use s3lite_types::cmd::{
    CheckPartsResp, DeleteOptions, DiskInfo, DiskInfoOptions, Endpoint, FileInfo, FileInfoVersions, ObjectPartInfo,
    RawFileInfo, RenameDataResp, RenameOptions, StatInfo, StorageError, UpdateMetadataOpts, VolInfo,
};
use s3lite_types::reloc::erasure::{BitrotVerifier, WalkDirOptions};
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_types::reloc::xl_consts::ReadOptions;
use std::io::Cursor;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite};

/// The MRF list kept by one drive across worker restarts.
pub(super) struct MrfDrive {
    pub(super) saved: Mutex<Option<Vec<u8>>>,
    pub(super) fail_next_write: Arc<AtomicBool>,
    pub(super) path: StoragePath,
}

#[async_trait]
impl StorageAPI for MrfDrive {
    async fn create_file(&self, _: &Ctx, original: String, path: StoragePath, source: FileSource<'_>) -> Result<()> {
        assert!(original.is_empty());
        assert_eq!(
            (path.volume, path.path),
            (self.path.volume.clone(), self.path.path.clone())
        );
        assert_eq!(source.size, -1);
        if self.fail_next_write.swap(false, Ordering::SeqCst) {
            return Err(StorageError::DiskFull.into());
        }
        let mut data = Vec::new();
        source.reader.read_to_end(&mut data).await?;
        *self.saved.lock().unwrap() = Some(data);
        Ok(())
    }

    async fn read_file_stream(
        &self,
        _: &Ctx,
        path: StoragePath,
        offset: i64,
        length: i64,
    ) -> Result<Box<dyn AsyncRead + Unpin + Send>> {
        assert_eq!(
            (path.volume, path.path),
            (self.path.volume.clone(), self.path.path.clone())
        );
        assert_eq!((offset, length), (0, -1));
        let bytes = self.saved.lock().unwrap().clone().ok_or(StorageError::FileNotFound)?;
        Ok(Box::new(Cursor::new(bytes)))
    }

    async fn delete(&self, _: &Ctx, volume: String, path: String, options: DeleteOptions) -> Result<()> {
        assert_eq!((volume, path), (self.path.volume.clone(), self.path.path.clone()));
        assert!(!options.recursive);
        assert!(self.saved.lock().unwrap().take().is_some());
        Ok(())
    }
    fn string(&self) -> String {
        panic!("unexpected MRF drive call: string");
    }

    fn is_online(&self) -> bool {
        panic!("unexpected MRF drive call: is_online");
    }

    fn last_conn(&self) -> Timestamp {
        panic!("unexpected MRF drive call: last_conn");
    }

    fn is_local(&self) -> bool {
        panic!("unexpected MRF drive call: is_local");
    }

    fn hostname(&self) -> String {
        panic!("unexpected MRF drive call: hostname");
    }

    fn endpoint(&self) -> Endpoint {
        panic!("unexpected MRF drive call: endpoint");
    }

    fn close(&self) -> Result<()> {
        panic!("unexpected MRF drive call: close");
    }

    fn get_disk_id(&self) -> Result<String> {
        panic!("unexpected MRF drive call: get_disk_id");
    }

    fn set_disk_id(&self, _id: &str) {
        panic!("unexpected MRF drive call: set_disk_id");
    }

    fn healing(&self) -> Option<HealingTracker> {
        panic!("unexpected MRF drive call: healing");
    }

    async fn disk_info(&self, _ctx: &Ctx, _options: DiskInfoOptions) -> Result<DiskInfo> {
        panic!("unexpected MRF drive call: disk_info");
    }

    async fn ns_scanner(&self, _ctx: &Ctx, _cache: DataUsageCache, _options: NSScannerOpts) -> Result<DataUsageCache> {
        panic!("unexpected MRF drive call: ns_scanner");
    }

    async fn make_vol(&self, _ctx: &Ctx, _volume: String) -> Result<()> {
        panic!("unexpected MRF drive call: make_vol");
    }

    async fn make_vol_bulk(&self, _ctx: &Ctx, _volumes: Vec<String>) -> Result<()> {
        panic!("unexpected MRF drive call: make_vol_bulk");
    }

    async fn list_vols(&self, _ctx: &Ctx) -> Result<Vec<VolInfo>> {
        panic!("unexpected MRF drive call: list_vols");
    }

    async fn stat_vol(&self, _ctx: &Ctx, _volume: String) -> Result<VolInfo> {
        panic!("unexpected MRF drive call: stat_vol");
    }

    async fn delete_vol(&self, _ctx: &Ctx, _volume: String, _force_delete: bool) -> Result<()> {
        panic!("unexpected MRF drive call: delete_vol");
    }

    async fn walk_dir(
        &self,
        _ctx: &Ctx,
        _options: WalkDirOptions,
        _wr: &mut (dyn AsyncWrite + Unpin + Send),
    ) -> Result<()> {
        panic!("unexpected MRF drive call: walk_dir");
    }

    async fn delete_version(
        &self,
        _ctx: &Ctx,
        _path: StoragePath,
        _file_info: FileInfo,
        _del: DeleteVersionOpts,
    ) -> Result<()> {
        panic!("unexpected MRF drive call: delete_version");
    }

    async fn delete_versions(
        &self,
        _ctx: &Ctx,
        _volume: String,
        _versions: Vec<FileInfoVersions>,
        _options: DeleteOptions,
    ) -> Vec<Option<anyhow::Error>> {
        panic!("unexpected MRF drive call: delete_versions");
    }

    async fn delete_bulk(&self, _ctx: &Ctx, _volume: String, _paths: Vec<String>) -> Result<()> {
        panic!("unexpected MRF drive call: delete_bulk");
    }

    async fn write_metadata(
        &self,
        _ctx: &Ctx,
        _origvolume: String,
        _path: StoragePath,
        _file_info: FileInfo,
    ) -> Result<()> {
        panic!("unexpected MRF drive call: write_metadata");
    }

    async fn update_metadata(
        &self,
        _ctx: &Ctx,
        _path: StoragePath,
        _file_info: FileInfo,
        _options: UpdateMetadataOpts,
    ) -> Result<()> {
        panic!("unexpected MRF drive call: update_metadata");
    }

    async fn read_version(&self, _ctx: &Ctx, _loc: VersionLoc, _options: ReadOptions) -> Result<FileInfo> {
        panic!("unexpected MRF drive call: read_version");
    }

    async fn read_xl(&self, _ctx: &Ctx, _volume: String, _path: String, _read_data: bool) -> Result<RawFileInfo> {
        panic!("unexpected MRF drive call: read_xl");
    }

    async fn rename_data(
        &self,
        _ctx: &Ctx,
        _mv: RenameMove,
        _file_info: FileInfo,
        _options: RenameOptions,
    ) -> Result<RenameDataResp> {
        panic!("unexpected MRF drive call: rename_data");
    }

    async fn list_dir(
        &self,
        _ctx: &Ctx,
        _origvolume: String,
        _directory: StoragePath,
        _count: isize,
    ) -> Result<Vec<String>> {
        panic!("unexpected MRF drive call: list_dir");
    }

    async fn read_file(
        &self,
        _ctx: &Ctx,
        _path: StoragePath,
        _destination: FileSlice<'_>,
        _verifier: Option<&mut BitrotVerifier>,
    ) -> Result<i64> {
        panic!("unexpected MRF drive call: read_file");
    }

    async fn append_file(&self, _ctx: &Ctx, _volume: String, _path: String, _buffer: Vec<u8>) -> Result<()> {
        panic!("unexpected MRF drive call: append_file");
    }

    async fn rename_file(&self, _ctx: &Ctx, _mv: RenameMove) -> Result<()> {
        panic!("unexpected MRF drive call: rename_file");
    }

    async fn rename_part(&self, _ctx: &Ctx, _mv: RenameMove, _metadata: Vec<u8>, _skip_parent: String) -> Result<()> {
        panic!("unexpected MRF drive call: rename_part");
    }

    async fn check_parts(
        &self,
        _ctx: &Ctx,
        _volume: String,
        _path: String,
        _file_info: FileInfo,
    ) -> Result<Box<CheckPartsResp>> {
        panic!("unexpected MRF drive call: check_parts");
    }

    async fn verify_file(
        &self,
        _ctx: &Ctx,
        _volume: String,
        _path: String,
        _file_info: FileInfo,
    ) -> Result<Box<CheckPartsResp>> {
        panic!("unexpected MRF drive call: verify_file");
    }

    async fn stat_info_file(&self, _ctx: &Ctx, _volume: String, _path: String, _glob: bool) -> Result<Vec<StatInfo>> {
        panic!("unexpected MRF drive call: stat_info_file");
    }

    async fn read_parts(
        &self,
        _ctx: &Ctx,
        _bucket: String,
        _part_meta_paths: Vec<String>,
    ) -> Result<Vec<Option<Box<ObjectPartInfo>>>> {
        panic!("unexpected MRF drive call: read_parts");
    }

    async fn clean_abandoned_data(&self, _ctx: &Ctx, _volume: String, _path: String) -> Result<()> {
        panic!("unexpected MRF drive call: clean_abandoned_data");
    }

    async fn write_all(&self, _ctx: &Ctx, _volume: String, _path: String, _bytes: Vec<u8>) -> Result<()> {
        panic!("unexpected MRF drive call: write_all");
    }

    async fn read_all(&self, _ctx: &Ctx, _volume: String, _path: String) -> Result<Vec<u8>> {
        panic!("unexpected MRF drive call: read_all");
    }

    fn get_disk_loc(&self) -> (isize, isize, isize) {
        panic!("unexpected MRF drive call: get_disk_loc");
    }
}
