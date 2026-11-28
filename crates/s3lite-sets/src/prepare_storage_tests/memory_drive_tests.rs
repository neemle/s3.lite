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
use std::collections::HashMap;
use std::sync::{Mutex, atomic::{AtomicUsize, Ordering}};
use tokio::io::{AsyncRead, AsyncWrite};

#[derive(Default)]
pub(crate) struct MemoryDrive {
    pub(super) endpoint: Endpoint,
    pub(super) files: Mutex<HashMap<(String, String), Vec<u8>>>,
    pub(super) volumes: Mutex<HashMap<String, Timestamp>>,
    pub(crate) closes: AtomicUsize,
    pub(super) refuses_volume_creation: std::sync::atomic::AtomicBool,
    pub(super) disk_id_read_error: Mutex<Option<StorageError>>,
    pub(super) file_read_error: Mutex<Option<StorageError>>,
    pub(super) volume_list_error: Mutex<Option<StorageError>>,
    pub(super) directory_list_error: Mutex<Option<StorageError>>,
    pub(super) tracker: Mutex<Option<HealingTracker>>,
    pub(super) online_samples: Mutex<std::collections::VecDeque<bool>>,
    disk_id: Mutex<String>,
}

impl MemoryDrive {
    pub(crate) fn with_endpoint(endpoint: Endpoint) -> Self {
        Self { endpoint, ..Default::default() }
    }
}

#[async_trait]
impl StorageAPI for MemoryDrive {
    fn string(&self) -> String {
        self.endpoint.string()
    }

    fn is_online(&self) -> bool {
        self.online_samples.lock().unwrap().pop_front().unwrap_or(true)
    }

    fn last_conn(&self) -> Timestamp {
        Timestamp::default()
    }

    fn is_local(&self) -> bool {
        self.endpoint.is_local
    }

    fn hostname(&self) -> String {
        self.endpoint.host.clone()
    }

    fn endpoint(&self) -> Endpoint {
        self.endpoint.clone()
    }

    fn close(&self) -> Result<()> {
        self.closes.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    fn get_disk_id(&self) -> Result<String> {
        if let Some(error) = self.disk_id_read_error.lock().unwrap().as_ref() {
            return Err(error.clone().into());
        }
        Ok(self.disk_id.lock().unwrap().clone())
    }

    fn set_disk_id(&self, id: &str) {
        *self.disk_id.lock().unwrap() = id.to_string();
    }

    fn healing(&self) -> Option<HealingTracker> {
        self.tracker.lock().unwrap().clone()
    }

    async fn disk_info(&self, _ctx: &Ctx, _options: DiskInfoOptions) -> Result<DiskInfo> {
        Ok(DiskInfo::default())
    }

    async fn ns_scanner(&self, _ctx: &Ctx, _cache: DataUsageCache, _options: NSScannerOpts) -> Result<DataUsageCache> {
        panic!("unexpected storage operation: ns_scanner")
    }

    async fn make_vol(&self, _ctx: &Ctx, volume: String) -> Result<()> {
        if self.refuses_volume_creation.load(Ordering::SeqCst) {
            return Err(StorageError::DiskAccessDenied.into());
        }
        match self.volumes.lock().unwrap().entry(volume) {
            std::collections::hash_map::Entry::Occupied(_) => Err(StorageError::VolumeExists.into()),
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(Timestamp::now());
                Ok(())
            }
        }
    }

    async fn make_vol_bulk(&self, _ctx: &Ctx, volumes: Vec<String>) -> Result<()> {
        let mut known = self.volumes.lock().unwrap();
        for volume in volumes {
            known.entry(volume).or_insert_with(Timestamp::now);
        }
        Ok(())
    }

    async fn list_vols(&self, _ctx: &Ctx) -> Result<Vec<VolInfo>> {
        if let Some(error) = *self.volume_list_error.lock().unwrap() {
            return Err(error.into());
        }
        Ok(self.volumes.lock().unwrap().iter().filter(|(name, _)| !name.contains('/')).map(|(name, created)| VolInfo {
            name: name.clone(), created: *created, ..Default::default()
        }).collect())
    }

    async fn stat_vol(&self, _ctx: &Ctx, volume: String) -> Result<VolInfo> {
        let known = self.volumes.lock().unwrap();
        let created = *known.get(&volume).ok_or(StorageError::VolumeNotFound)?;
        Ok(VolInfo { name: volume, created, ..Default::default() })
    }

    async fn delete_vol(&self, _ctx: &Ctx, volume: String, _force_delete: bool) -> Result<()> {
        self.volumes.lock().unwrap().remove(&volume).map(|_| ()).ok_or_else(|| StorageError::VolumeNotFound.into())
    }

    async fn walk_dir(
        &self,
        _ctx: &Ctx,
        _options: WalkDirOptions,
        _wr: &mut (dyn AsyncWrite + Unpin + Send),
    ) -> Result<()> {
        panic!("unexpected storage operation: walk_dir")
    }

    async fn delete_version(&self, _ctx: &Ctx, _path: StoragePath, _file_info: FileInfo, _del: DeleteVersionOpts) -> Result<()> {
        panic!("unexpected storage operation: delete_version")
    }

    async fn delete_versions(
        &self,
        _ctx: &Ctx,
        _volume: String,
        _versions: Vec<FileInfoVersions>,
        _options: DeleteOptions,
    ) -> Vec<Option<anyhow::Error>> {
        panic!("unexpected storage operation: delete_versions")
    }

    async fn delete_bulk(&self, _ctx: &Ctx, _volume: String, _paths: Vec<String>) -> Result<()> {
        panic!("unexpected storage operation: delete_bulk")
    }

    async fn write_metadata(&self, _ctx: &Ctx, _origvolume: String, _path: StoragePath, _file_info: FileInfo) -> Result<()> {
        panic!("unexpected storage operation: write_metadata")
    }

    async fn update_metadata(&self, _ctx: &Ctx, _path: StoragePath, _file_info: FileInfo, _options: UpdateMetadataOpts)
        -> Result<()> {
        panic!("unexpected storage operation: update_metadata")
    }

    async fn read_version(&self, _ctx: &Ctx, _loc: VersionLoc, _options: ReadOptions) -> Result<FileInfo> {
        panic!("unexpected storage operation: read_version")
    }

    async fn read_xl(&self, _ctx: &Ctx, _volume: String, _path: String, _read_data: bool) -> Result<RawFileInfo> {
        panic!("unexpected storage operation: read_xl")
    }

    async fn rename_data(
        &self,
        _ctx: &Ctx,
        _mv: RenameMove,
        _file_info: FileInfo,
        _options: RenameOptions,
    ) -> Result<RenameDataResp> {
        panic!("unexpected storage operation: rename_data")
    }

    async fn list_dir(&self, _ctx: &Ctx, _origvolume: String, directory: StoragePath, count: isize) -> Result<Vec<String>> {
        if let Some(error) = *self.directory_list_error.lock().unwrap() {
            return Err(error.into());
        }
        let prefix = format!("{}/{}/", directory.volume, directory.path.trim_end_matches('/'));
        let volumes = self.volumes.lock().unwrap();
        let mut matches: Vec<_> = volumes.keys().filter_map(|path| path.strip_prefix(&prefix))
            .filter(|name| !name.contains('/')).map(str::to_owned).collect();
        if matches.is_empty() {
            return Err(StorageError::FileNotFound.into());
        }
        matches.sort();
        if count >= 0 {
            matches.truncate(count as usize);
        }
        Ok(matches)
    }

    async fn read_file(
        &self,
        _ctx: &Ctx,
        _path: StoragePath,
        _destination: FileSlice<'_>,
        _verifier: Option<&mut BitrotVerifier>,
    ) -> Result<i64> {
        panic!("unexpected storage operation: read_file")
    }

    async fn append_file(&self, _ctx: &Ctx, _volume: String, _path: String, _buffer: Vec<u8>) -> Result<()> {
        panic!("unexpected storage operation: append_file")
    }

    async fn create_file(&self, _ctx: &Ctx, _origvolume: String, _path: StoragePath, _source: FileSource<'_>) -> Result<()> {
        panic!("unexpected storage operation: create_file")
    }

    async fn read_file_stream(
        &self,
        _ctx: &Ctx,
        _path: StoragePath,
        _offset: i64,
        _length: i64,
    ) -> Result<Box<dyn AsyncRead + Unpin + Send>> {
        panic!("unexpected storage operation: read_file_stream")
    }

    async fn rename_file(&self, _ctx: &Ctx, mv: RenameMove) -> Result<()> {
        let mut files = self.files.lock().unwrap();
        let bytes = files.remove(&(mv.src.volume, mv.src.path)).ok_or(StorageError::FileNotFound)?;
        files.insert((mv.dst.volume, mv.dst.path), bytes);
        Ok(())
    }

    async fn rename_part(&self, _ctx: &Ctx, _mv: RenameMove, _metadata: Vec<u8>, _skip_parent: String) -> Result<()> {
        panic!("unexpected storage operation: rename_part")
    }

    async fn check_parts(
        &self,
        _ctx: &Ctx,
        _volume: String,
        _path: String,
        _file_info: FileInfo,
    ) -> Result<Box<CheckPartsResp>> {
        panic!("unexpected storage operation: check_parts")
    }

    async fn delete(&self, _ctx: &Ctx, volume: String, path: String, _options: DeleteOptions) -> Result<()> {
        self.files.lock().unwrap().remove(&(volume, path));
        Ok(())
    }

    async fn verify_file(
        &self,
        _ctx: &Ctx,
        _volume: String,
        _path: String,
        _file_info: FileInfo,
    ) -> Result<Box<CheckPartsResp>> {
        panic!("unexpected storage operation: verify_file")
    }

    async fn stat_info_file(&self, _ctx: &Ctx, _volume: String, _path: String, _glob: bool) -> Result<Vec<StatInfo>> {
        panic!("unexpected storage operation: stat_info_file")
    }

    async fn read_parts(
        &self,
        _ctx: &Ctx,
        _bucket: String,
        _part_meta_paths: Vec<String>,
    ) -> Result<Vec<Option<Box<ObjectPartInfo>>>> {
        panic!("unexpected storage operation: read_parts")
    }

    async fn clean_abandoned_data(&self, _ctx: &Ctx, _volume: String, _path: String) -> Result<()> {
        panic!("unexpected storage operation: clean_abandoned_data")
    }

    async fn write_all(&self, _ctx: &Ctx, volume: String, path: String, bytes: Vec<u8>) -> Result<()> {
        self.files.lock().unwrap().insert((volume, path), bytes);
        Ok(())
    }

    async fn read_all(&self, _ctx: &Ctx, volume: String, path: String) -> Result<Vec<u8>> {
        if let Some(error) = self.file_read_error.lock().unwrap().as_ref() {
            return Err(error.clone().into());
        }
        self.files.lock().unwrap().get(&(volume, path)).cloned().ok_or_else(|| StorageError::FileNotFound.into())
    }

    fn get_disk_loc(&self) -> (isize, isize, isize) {
        (self.endpoint.pool_idx as isize, self.endpoint.set_idx as isize, self.endpoint.disk_idx as isize)
    }
}
