//! Storage port. Replaces Go `StorageAPI` (cmd/storage-interface.go).
use s3lite_time::Timestamp;
use crate::cmd::healing_tracker::healingTracker;
use s3lite_types::cmd::{
    CheckPartsResp, DeleteOptions, DiskInfo, DiskInfoOptions, Endpoint, FileInfo, FileInfoVersions, ObjectPartInfo,
    RawFileInfo, RenameDataResp, RenameOptions, StatInfo, UpdateMetadataOpts, VolInfo,
};
use s3lite_types::reloc::erasure::{BitrotVerifier, WalkDirOptions};
use s3lite_types::reloc::usage_cache::{dataUsageCache, dataUsageEntry};
use s3lite_types::reloc::xl_consts::ReadOptions;
use crate::admin_types;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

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
    pub versionID: String,
}

// DeleteVersionOpts - the delete options of DeleteVersion.
pub struct DeleteVersionOpts {
    pub forceDelMarker: bool,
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
    pub updates: Option<mpsc::Sender<dataUsageEntry>>,
    pub scanMode: admin_types::HealScanMode,
    pub shouldSleep: Box<dyn Fn() -> bool + Send + Sync>,
}

// StorageAPI interface.
#[async_trait]
pub trait StorageAPI: Send + Sync {
    // Stringified version of disk.
    fn String(&self) -> String;

    // Storage operations.

    // Returns true if disk is online and its valid i.e valid format.json.
    // This has nothing to do with if the drive is hung or not responding.
    // For that individual storage API calls will fail properly. The purpose
    // of this function is to know if the "drive" has "format.json" or not
    // if it has a "format.json" then is it correct "format.json" or not.
    fn IsOnline(&self) -> bool;

    // Returns the last time this disk (re)-connected
    fn LastConn(&self) -> Timestamp;

    // Indicates if disk is local or not.
    fn IsLocal(&self) -> bool;

    // Returns hostname if disk is remote.
    fn Hostname(&self) -> String;

    // Returns the entire endpoint.
    fn Endpoint(&self) -> Endpoint;

    // Close the disk, mark it purposefully closed, only implemented for remote disks.
    fn Close(&self) -> Result<()>;

    // Returns the unique 'uuid' of this disk.
    fn GetDiskID(&self) -> Result<String>;

    // Set a unique 'uuid' for this disk, only used when
    // disk is replaced and formatted.
    fn SetDiskID(&self, id: &str);

    // Returns healing information for a newly replaced disk,
    // returns 'nil' once healing is complete or if the disk
    // has never been replaced.
    fn Healing(&self) -> Option<healingTracker>;
    async fn DiskInfo(&self, ctx: &Ctx, opts: DiskInfoOptions) -> Result<DiskInfo>;
    async fn NSScanner(&self, ctx: &Ctx, cache: dataUsageCache, opts: NSScannerOpts) -> Result<dataUsageCache>;

    // Volume operations.
    async fn MakeVol(&self, ctx: &Ctx, volume: String) -> Result<()>;
    async fn MakeVolBulk(&self, ctx: &Ctx, volumes: Vec<String>) -> Result<()>;
    async fn ListVols(&self, ctx: &Ctx) -> Result<Vec<VolInfo>>;
    async fn StatVol(&self, ctx: &Ctx, volume: String) -> Result<VolInfo>;
    async fn DeleteVol(&self, ctx: &Ctx, volume: String, forceDelete: bool) -> Result<()>;

    // WalkDir will walk a directory on disk and return a metacache stream on wr.
    async fn WalkDir(
        &self,
        ctx: &Ctx,
        opts: WalkDirOptions,
        wr: &mut (dyn AsyncWrite + Unpin + Send),
    ) -> Result<()>;

    // Metadata operations
    async fn DeleteVersion(&self, ctx: &Ctx, p: StoragePath, fi: FileInfo, del: DeleteVersionOpts) -> Result<()>;
    async fn DeleteVersions(
        &self,
        ctx: &Ctx,
        volume: String,
        versions: Vec<FileInfoVersions>,
        opts: DeleteOptions,
    ) -> Vec<Option<anyhow::Error>>;
    async fn DeleteBulk(&self, ctx: &Ctx, volume: String, paths: Vec<String>) -> Result<()>;
    async fn WriteMetadata(&self, ctx: &Ctx, origvolume: String, p: StoragePath, fi: FileInfo) -> Result<()>;
    async fn UpdateMetadata(&self, ctx: &Ctx, p: StoragePath, fi: FileInfo, opts: UpdateMetadataOpts)
        -> Result<()>;
    async fn ReadVersion(&self, ctx: &Ctx, loc: VersionLoc, opts: ReadOptions) -> Result<FileInfo>;
    async fn ReadXL(&self, ctx: &Ctx, volume: String, path: String, readData: bool) -> Result<RawFileInfo>;
    async fn RenameData(
        &self,
        ctx: &Ctx,
        mv: RenameMove,
        fi: FileInfo,
        opts: RenameOptions,
    ) -> Result<RenameDataResp>;

    // File operations.
    async fn ListDir(&self, ctx: &Ctx, origvolume: String, dir: StoragePath, count: isize) -> Result<Vec<String>>;
    async fn ReadFile(
        &self,
        ctx: &Ctx,
        p: StoragePath,
        dst: FileSlice<'_>,
        verifier: Option<&mut BitrotVerifier>,
    ) -> Result<i64>;
    async fn AppendFile(&self, ctx: &Ctx, volume: String, path: String, buf: Vec<u8>) -> Result<()>;
    async fn CreateFile(&self, ctx: &Ctx, origvolume: String, p: StoragePath, src: FileSource<'_>) -> Result<()>;
    async fn ReadFileStream(
        &self,
        ctx: &Ctx,
        p: StoragePath,
        offset: i64,
        length: i64,
    ) -> Result<Box<dyn AsyncRead + Unpin + Send>>;
    async fn RenameFile(&self, ctx: &Ctx, mv: RenameMove) -> Result<()>;
    async fn RenamePart(&self, ctx: &Ctx, mv: RenameMove, meta: Vec<u8>, skipParent: String) -> Result<()>;
    async fn CheckParts(
        &self,
        ctx: &Ctx,
        volume: String,
        path: String,
        fi: FileInfo,
    ) -> Result<Box<CheckPartsResp>>;
    async fn Delete(&self, ctx: &Ctx, volume: String, path: String, opts: DeleteOptions) -> Result<()>;
    async fn VerifyFile(
        &self,
        ctx: &Ctx,
        volume: String,
        path: String,
        fi: FileInfo,
    ) -> Result<Box<CheckPartsResp>>;
    async fn StatInfoFile(&self, ctx: &Ctx, volume: String, path: String, glob: bool) -> Result<Vec<StatInfo>>;
    async fn ReadParts(
        &self,
        ctx: &Ctx,
        bucket: String,
        partMetaPaths: Vec<String>,
    ) -> Result<Vec<Option<Box<ObjectPartInfo>>>>;
    async fn CleanAbandonedData(&self, ctx: &Ctx, volume: String, path: String) -> Result<()>;

    // Write all data, syncs the data to disk.
    // Should be used for smaller payloads.
    async fn WriteAll(&self, ctx: &Ctx, volume: String, path: String, b: Vec<u8>) -> Result<()>;

    // Read all.
    async fn ReadAll(&self, ctx: &Ctx, volume: String, path: String) -> Result<Vec<u8>>;
    fn GetDiskLoc(&self) -> (isize, isize, isize); // Retrieve location indexes.

    // Go type assertion `disk.(*xlStorageDiskIDCheck)`: an implementation that wants to be found by
    // concrete type returns `Some(self)`; the default is "not that type".
    fn as_any_arc(self: Arc<Self>) -> Option<Arc<dyn std::any::Any + Send + Sync>> {
        None
    }
}
