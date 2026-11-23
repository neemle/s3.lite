//! Storage port. Replaces Go `StorageAPI` (cmd/storage-interface.go).
use s3lite_time::Timestamp;
use crate::cmd::healing_tracker::HealingTracker;
use s3lite_types::cmd::{
    CheckPartsResp, DeleteOptions, DiskInfo, DiskInfoOptions, Endpoint, FileInfo, FileInfoVersions, ObjectPartInfo,
    RawFileInfo, RenameDataResp, RenameOptions, StatInfo, UpdateMetadataOpts, VolInfo,
};
use s3lite_types::reloc::erasure::{BitrotVerifier, WalkDirOptions};
use s3lite_types::reloc::usage_cache::{DataUsageCache, DataUsageEntry};
use s3lite_types::reloc::xl_consts::ReadOptions;
use crate::admin_types;
use anyhow::anyhow;
use crate::prelude::Result;
use std::sync::Arc;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_ctx::Ctx;
use async_trait::async_trait;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc;

// StoragePath addresses a file of a volume.
#[derive(Clone, Debug, Default)]
pub struct StoragePath {
    pub volume: String,
    pub path: String,
}

impl StoragePath {
    pub fn new(volume: impl Into<String>, path: impl Into<String>) -> Self {
        StoragePath {
            volume: volume.into(),
            path: path.into(),
        }
    }
}

// RenameMove names the source and the destination of a rename.
#[derive(Clone, Debug, Default)]
pub struct RenameMove {
    pub src: StoragePath,
    pub dst: StoragePath,
}

// VersionLoc addresses one version of an object's xl.meta (origvolume: optional volume to check for existence).
#[derive(Clone, Debug, Default)]
pub struct VersionLoc {
    pub origvolume: String,
    pub path: StoragePath,
    pub version_id: String,
}

// DeleteVersionOpts - the delete options of DeleteVersion.
pub struct DeleteVersionOpts {
    pub force_del_marker: bool,
    pub opts: DeleteOptions,
}

// FileSlice is the destination of ReadFile: `buf` is filled with the file's bytes from `offset`.
pub struct FileSlice<'a> {
    pub offset: i64,
    pub buf: &'a mut [u8],
}

// FileSource is the content of CreateFile: `size` bytes read from `reader`.
pub struct FileSource<'a> {
    pub size: i64,
    pub reader: &'a mut (dyn AsyncRead + Unpin + Send),
}

// NSScannerOpts - the progress channel, scan mode and pacing function of a namespace scan.
pub struct NSScannerOpts {
    pub updates: Option<mpsc::Sender<DataUsageEntry>>,
    pub scan_mode: admin_types::HealScanMode,
    pub should_sleep: Box<dyn Fn() -> bool + Send + Sync>,
}

// StorageAPI interface.
#[async_trait]
pub trait StorageAPI: Send + Sync {
    // Stringified version of disk.
    fn string(&self) -> String;

    // Storage operations.

    // Returns true if disk is online and its valid i.e valid format.json.
    // This has nothing to do with if the drive is hung or not responding.
    // For that individual storage API calls will fail properly. The purpose
    // of this function is to know if the "drive" has "format.json" or not
    // if it has a "format.json" then is it correct "format.json" or not.
    fn is_online(&self) -> bool;

    // Returns the last time this disk (re)-connected
    fn last_conn(&self) -> Timestamp;

    // Indicates if disk is local or not.
    fn is_local(&self) -> bool;

    // Returns hostname if disk is remote.
    fn hostname(&self) -> String;

    // Returns the entire endpoint.
    fn endpoint(&self) -> Endpoint;

    // Close the disk, mark it purposefully closed, only implemented for remote disks.
    fn close(&self) -> Result<()>;

    // Returns the unique 'uuid' of this disk.
    fn get_disk_id(&self) -> Result<String>;

    // Set a unique 'uuid' for this disk, only used when
    // disk is replaced and formatted.
    fn set_disk_id(&self, id: &str);

    // Returns healing information for a newly replaced disk,
    // returns 'nil' once healing is complete or if the disk
    // has never been replaced.
    fn healing(&self) -> Option<HealingTracker>;
    async fn disk_info(&self, ctx: &Ctx, options: DiskInfoOptions) -> Result<DiskInfo>;
    async fn ns_scanner(&self, ctx: &Ctx, cache: DataUsageCache, options: NSScannerOpts) -> Result<DataUsageCache>;

    // Volume operations.
    async fn make_vol(&self, ctx: &Ctx, volume: String) -> Result<()>;
    async fn make_vol_bulk(&self, ctx: &Ctx, volumes: Vec<String>) -> Result<()>;
    async fn list_vols(&self, ctx: &Ctx) -> Result<Vec<VolInfo>>;
    async fn stat_vol(&self, ctx: &Ctx, volume: String) -> Result<VolInfo>;
    async fn delete_vol(&self, ctx: &Ctx, volume: String, force_delete: bool) -> Result<()>;

    // WalkDir will walk a directory on disk and return a metacache stream on wr.
    async fn walk_dir(
        &self,
        ctx: &Ctx,
        options: WalkDirOptions,
        wr: &mut (dyn AsyncWrite + Unpin + Send),
    ) -> Result<()>;

    // Metadata operations
    async fn delete_version(&self, ctx: &Ctx, path: StoragePath, file_info: FileInfo, del: DeleteVersionOpts) -> Result<()>;
    async fn delete_versions(
        &self,
        ctx: &Ctx,
        volume: String,
        versions: Vec<FileInfoVersions>,
        options: DeleteOptions,
    ) -> Vec<Option<anyhow::Error>>;
    async fn delete_bulk(&self, ctx: &Ctx, volume: String, paths: Vec<String>) -> Result<()>;
    async fn write_metadata(&self, ctx: &Ctx, origvolume: String, path: StoragePath, file_info: FileInfo) -> Result<()>;
    async fn update_metadata(&self, ctx: &Ctx, path: StoragePath, file_info: FileInfo, options: UpdateMetadataOpts)
        -> Result<()>;
    async fn read_version(&self, ctx: &Ctx, loc: VersionLoc, options: ReadOptions) -> Result<FileInfo>;
    async fn read_xl(&self, ctx: &Ctx, volume: String, path: String, read_data: bool) -> Result<RawFileInfo>;
    async fn rename_data(
        &self,
        ctx: &Ctx,
        mv: RenameMove,
        file_info: FileInfo,
        options: RenameOptions,
    ) -> Result<RenameDataResp>;

    // File operations.
    async fn list_dir(&self, ctx: &Ctx, origvolume: String, directory: StoragePath, count: isize) -> Result<Vec<String>>;
    async fn read_file(
        &self,
        ctx: &Ctx,
        path: StoragePath,
        destination: FileSlice<'_>,
        verifier: Option<&mut BitrotVerifier>,
    ) -> Result<i64>;
    async fn append_file(&self, ctx: &Ctx, volume: String, path: String, buffer: Vec<u8>) -> Result<()>;
    async fn create_file(&self, ctx: &Ctx, origvolume: String, path: StoragePath, source: FileSource<'_>) -> Result<()>;
    async fn read_file_stream(
        &self,
        ctx: &Ctx,
        path: StoragePath,
        offset: i64,
        length: i64,
    ) -> Result<Box<dyn AsyncRead + Unpin + Send>>;
    async fn rename_file(&self, ctx: &Ctx, mv: RenameMove) -> Result<()>;
    async fn rename_part(&self, ctx: &Ctx, mv: RenameMove, metadata: Vec<u8>, skip_parent: String) -> Result<()>;
    async fn check_parts(
        &self,
        ctx: &Ctx,
        volume: String,
        path: String,
        file_info: FileInfo,
    ) -> Result<Box<CheckPartsResp>>;
    async fn delete(&self, ctx: &Ctx, volume: String, path: String, options: DeleteOptions) -> Result<()>;
    async fn verify_file(
        &self,
        ctx: &Ctx,
        volume: String,
        path: String,
        file_info: FileInfo,
    ) -> Result<Box<CheckPartsResp>>;
    async fn stat_info_file(&self, ctx: &Ctx, volume: String, path: String, glob: bool) -> Result<Vec<StatInfo>>;
    async fn read_parts(
        &self,
        ctx: &Ctx,
        bucket: String,
        part_meta_paths: Vec<String>,
    ) -> Result<Vec<Option<Box<ObjectPartInfo>>>>;
    async fn clean_abandoned_data(&self, ctx: &Ctx, volume: String, path: String) -> Result<()>;

    // Write all data, syncs the data to disk.
    // Should be used for smaller payloads.
    async fn write_all(&self, ctx: &Ctx, volume: String, path: String, bytes: Vec<u8>) -> Result<()>;

    // Read all.
    async fn read_all(&self, ctx: &Ctx, volume: String, path: String) -> Result<Vec<u8>>;
    fn get_disk_loc(&self) -> (isize, isize, isize); // Retrieve location indexes.

    // The number of calls that are queued or running on the drive (a hung drive shows a count that does not drain). A
    // drive that does not track its calls reports none.
    fn waiting_calls(&self) -> u32 {
        0
    }

    // Go type assertion `disk.(*xlStorageDiskIDCheck)`: an implementation that wants to be found by
    // concrete type returns `Some(self)`; the default is "not that type".
    fn as_any_arc(self: Arc<Self>) -> Option<Arc<dyn std::any::Any + Send + Sync>> {
        None
    }
}
