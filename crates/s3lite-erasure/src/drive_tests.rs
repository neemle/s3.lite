use crate::prelude::Result;
use s3lite_ctx::Ctx;
use s3lite_ports::{
    cmd::healing_tracker::HealingTracker,
    ports::storage::{
        DeleteVersionOpts, FileSlice, FileSource, NSScannerOpts, RenameMove, StorageAPI, StoragePath, VersionLoc,
    },
};
use s3lite_time::Timestamp;
use s3lite_types::{
    cmd::{
        CheckPartsResp, DeleteOptions, DiskInfo, DiskInfoOptions, Endpoint, FileInfo, FileInfoVersions, ObjectPartInfo,
        RawFileInfo, RenameDataResp, RenameOptions, StatInfo, StorageError, UpdateMetadataOpts, VolInfo,
    },
    reloc::{
        erasure::{BitrotVerifier, WalkDirOptions},
        usage_cache::DataUsageCache,
        xl_consts::{ReadOptions, XL_STORAGE_FORMAT_FILE},
    },
};
use std::{
    collections::HashMap,
    io::Cursor,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite};
use tokio::sync::Notify;

#[derive(Default)]
pub(crate) struct MemoryDrive {
    pub(crate) name: String,
    pub(crate) version: Option<FileInfo>,
    pub(crate) write_error: Option<StorageError>,
    pub(crate) read_error: Option<StorageError>,
    pub(crate) rename_error: Option<StorageError>,
    pub(crate) parts: Option<Vec<i32>>,
    pub(crate) verified_parts: Option<Vec<i32>>,
    pub(crate) files: Mutex<HashMap<(String, String), Vec<u8>>>,
    id: Mutex<String>,
    pub(crate) closed: AtomicBool,
    pub(crate) deleted: Notify,
    pub(crate) create_finished: Notify,
}

fn unsupported() -> ! {
    panic!("unexpected operation on an erasure test drive")
}

#[async_trait::async_trait]
impl StorageAPI for MemoryDrive {
    fn string(&self) -> String {
        self.name.clone()
    }

    fn close(&self) -> Result<()> {
        self.closed.store(true, Ordering::SeqCst);
        Ok(())
    }

    fn get_disk_id(&self) -> Result<String> {
        Ok(self.id.lock().unwrap().clone())
    }

    fn set_disk_id(&self, id: &str) {
        id.clone_into(&mut self.id.lock().unwrap());
    }

    fn hostname(&self) -> String {
        String::new()
    }

    fn is_local(&self) -> bool {
        true
    }

    fn endpoint(&self) -> Endpoint {
        s3lite_types::cmd::new_endpoint(&self.name).unwrap()
    }

    fn is_online(&self) -> bool {
        !self.closed.load(Ordering::SeqCst)
    }

    async fn disk_info(&self, _: &Ctx, _: DiskInfoOptions) -> Result<DiskInfo> {
        Ok(DiskInfo {
            endpoint: self.name.clone(),
            ..Default::default()
        })
    }

    async fn read_version(&self, _: &Ctx, _: VersionLoc, _: ReadOptions) -> Result<FileInfo> {
        self.version.clone().ok_or_else(|| StorageError::FileNotFound.into())
    }

    async fn write_metadata(&self, _: &Ctx, _: String, path: StoragePath, info: FileInfo) -> Result<()> {
        let bytes = serde_json::to_vec(&info)?;
        let key = format!("{}/{}", path.path, XL_STORAGE_FORMAT_FILE);
        self.write_all(&Ctx::background(), path.volume, key, bytes).await
    }

    async fn read_file(
        &self,
        ctx: &Ctx,
        path: StoragePath,
        destination: FileSlice<'_>,
        verifier: Option<&mut BitrotVerifier>,
    ) -> Result<i64> {
        let data = self.read_all(ctx, path.volume, path.path).await?;
        if let Some(verifier) = verifier {
            let mut hash = verifier.algorithm.new();
            hash.write_from(&data)?;
            if hash.sum(&[]) != verifier.sum {
                return Err(StorageError::FileCorrupt.into());
            }
        }
        let start = destination.offset as usize;
        let end = start + destination.buf.len();
        let chunk = data.get(start..end).ok_or(StorageError::LessData)?;
        destination.buf.copy_from_slice(chunk);
        Ok(chunk.len() as i64)
    }

    async fn create_file(&self, ctx: &Ctx, _: String, path: StoragePath, source: FileSource<'_>) -> Result<()> {
        let _finished = scopeguard::guard((), |()| self.create_finished.notify_one());
        if let Some(error) = self.write_error {
            return Err(error.into());
        }
        let mut bytes = Vec::new();
        source.reader.read_to_end(&mut bytes).await?;
        if source.size >= 0 && bytes.len() as i64 != source.size {
            return Err(StorageError::LessData.into());
        }
        self.write_all(ctx, path.volume, path.path, bytes).await
    }

    async fn read_file_stream(
        &self,
        ctx: &Ctx,
        path: StoragePath,
        offset: i64,
        length: i64,
    ) -> Result<Box<dyn AsyncRead + Unpin + Send>> {
        let bytes = self.read_all(ctx, path.volume, path.path).await?;
        let mut source = Cursor::new(bytes);
        source.set_position(offset as u64);
        Ok(Box::new(source.take(length as u64)))
    }

    async fn rename_file(&self, _: &Ctx, mv: RenameMove) -> Result<()> {
        if let Some(error) = self.rename_error {
            return Err(error.into());
        }
        let mut files = self.files.lock().unwrap();
        let data = files
            .remove(&(mv.src.volume, mv.src.path))
            .ok_or(StorageError::FileNotFound)?;
        files.insert((mv.dst.volume, mv.dst.path), data);
        Ok(())
    }

    async fn delete(&self, _: &Ctx, volume: String, name: String, _: DeleteOptions) -> Result<()> {
        self.files.lock().unwrap().remove(&(volume, name));
        self.deleted.notify_one();
        Ok(())
    }

    async fn write_all(&self, _: &Ctx, volume: String, name: String, bytes: Vec<u8>) -> Result<()> {
        if let Some(error) = self.write_error {
            return Err(error.into());
        }
        self.files.lock().unwrap().insert((volume, name), bytes);
        Ok(())
    }

    async fn read_all(&self, _: &Ctx, volume: String, name: String) -> Result<Vec<u8>> {
        if let Some(error) = self.read_error {
            return Err(error.into());
        }
        self.files
            .lock()
            .unwrap()
            .get(&(volume, name))
            .cloned()
            .ok_or_else(|| StorageError::FileNotFound.into())
    }

    async fn check_parts(&self, _: &Ctx, _: String, _: String, _: FileInfo) -> Result<Box<CheckPartsResp>> {
        let results = self.parts.clone().ok_or(StorageError::DiskNotFound)?;
        Ok(Box::new(CheckPartsResp { results }))
    }

    async fn verify_file(&self, _: &Ctx, _: String, _: String, _: FileInfo) -> Result<Box<CheckPartsResp>> {
        let results = self.verified_parts.clone().ok_or(StorageError::DiskNotFound)?;
        Ok(Box::new(CheckPartsResp { results }))
    }

    fn last_conn(&self) -> Timestamp {
        unsupported()
    }
    fn healing(&self) -> Option<HealingTracker> {
        None
    }
    fn get_disk_loc(&self) -> (isize, isize, isize) {
        (0, 0, 0)
    }
    async fn ns_scanner(&self, _: &Ctx, _: DataUsageCache, _: NSScannerOpts) -> Result<DataUsageCache> {
        unsupported()
    }
    async fn make_vol(&self, _: &Ctx, _: String) -> Result<()> {
        unsupported()
    }
    async fn make_vol_bulk(&self, _: &Ctx, _: Vec<String>) -> Result<()> {
        unsupported()
    }
    async fn list_vols(&self, _: &Ctx) -> Result<Vec<VolInfo>> {
        unsupported()
    }
    async fn stat_vol(&self, _: &Ctx, _: String) -> Result<VolInfo> {
        unsupported()
    }
    async fn delete_vol(&self, _: &Ctx, _: String, _: bool) -> Result<()> {
        unsupported()
    }
    async fn walk_dir(&self, _: &Ctx, _: WalkDirOptions, _: &mut (dyn AsyncWrite + Unpin + Send)) -> Result<()> {
        unsupported()
    }
    async fn delete_version(&self, _: &Ctx, _: StoragePath, _: FileInfo, _: DeleteVersionOpts) -> Result<()> {
        unsupported()
    }
    async fn delete_versions(
        &self,
        _: &Ctx,
        _: String,
        _: Vec<FileInfoVersions>,
        _: DeleteOptions,
    ) -> Vec<Option<anyhow::Error>> {
        unsupported()
    }
    async fn delete_bulk(&self, _: &Ctx, _: String, _: Vec<String>) -> Result<()> {
        unsupported()
    }
    async fn update_metadata(&self, _: &Ctx, _: StoragePath, _: FileInfo, _: UpdateMetadataOpts) -> Result<()> {
        unsupported()
    }
    async fn read_xl(&self, _: &Ctx, _: String, _: String, _: bool) -> Result<RawFileInfo> {
        unsupported()
    }
    async fn rename_data(&self, _: &Ctx, _: RenameMove, _: FileInfo, _: RenameOptions) -> Result<RenameDataResp> {
        unsupported()
    }
    async fn list_dir(&self, _: &Ctx, _: String, _: StoragePath, _: isize) -> Result<Vec<String>> {
        unsupported()
    }
    async fn append_file(&self, _: &Ctx, _: String, _: String, _: Vec<u8>) -> Result<()> {
        unsupported()
    }
    async fn rename_part(&self, _: &Ctx, _: RenameMove, _: Vec<u8>, _: String) -> Result<()> {
        unsupported()
    }
    async fn stat_info_file(&self, _: &Ctx, _: String, _: String, _: bool) -> Result<Vec<StatInfo>> {
        unsupported()
    }
    async fn read_parts(&self, _: &Ctx, _: String, _: Vec<String>) -> Result<Vec<Option<Box<ObjectPartInfo>>>> {
        unsupported()
    }
    async fn clean_abandoned_data(&self, _: &Ctx, _: String, _: String) -> Result<()> {
        unsupported()
    }
}
