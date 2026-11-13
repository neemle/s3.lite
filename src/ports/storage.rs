//! Storage port. Replaces Go `StorageAPI` (cmd/storage-interface.go).
use crate::cmd::*;
use crate::prelude::*;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use crate::vendor::context::Context;
use crate::madmin;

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
    fn LastConn(&self) -> DateTime<Utc>;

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
    async fn DiskInfo(&self, ctx: &Context, opts: DiskInfoOptions) -> Result<DiskInfo>;
    async fn NSScanner(
        &self,
        ctx: &Context,
        cache: dataUsageCache,
        updates: Option<mpsc::Sender<dataUsageEntry>>,
        scanMode: madmin::HealScanMode,
        shouldSleep: Box<dyn Fn() -> bool + Send + Sync>,
    ) -> Result<dataUsageCache>;

    // Volume operations.
    async fn MakeVol(&self, ctx: &Context, volume: String) -> Result<()>;
    async fn MakeVolBulk(&self, ctx: &Context, volumes: Vec<String>) -> Result<()>;
    async fn ListVols(&self, ctx: &Context) -> Result<Vec<VolInfo>>;
    async fn StatVol(&self, ctx: &Context, volume: String) -> Result<VolInfo>;
    async fn DeleteVol(&self, ctx: &Context, volume: String, forceDelete: bool) -> Result<()>;

    // WalkDir will walk a directory on disk and return a metacache stream on wr.
    async fn WalkDir(&self, ctx: &Context, opts: WalkDirOptions, wr: &mut (dyn AsyncWrite + Unpin + Send)) -> Result<()>;

    // Metadata operations
    async fn DeleteVersion(&self, ctx: &Context, volume: String, path: String, fi: FileInfo, forceDelMarker: bool, opts: DeleteOptions) -> Result<()>;
    async fn DeleteVersions(&self, ctx: &Context, volume: String, versions: Vec<FileInfoVersions>, opts: DeleteOptions) -> Vec<Option<anyhow::Error>>;
    async fn DeleteBulk(&self, ctx: &Context, volume: String, paths: Vec<String>) -> Result<()>;
    async fn WriteMetadata(&self, ctx: &Context, origvolume: String, volume: String, path: String, fi: FileInfo) -> Result<()>;
    async fn UpdateMetadata(&self, ctx: &Context, volume: String, path: String, fi: FileInfo, opts: UpdateMetadataOpts) -> Result<()>;
    async fn ReadVersion(&self, ctx: &Context, origvolume: String, volume: String, path: String, versionID: String, opts: ReadOptions) -> Result<FileInfo>;
    async fn ReadXL(&self, ctx: &Context, volume: String, path: String, readData: bool) -> Result<RawFileInfo>;
    async fn RenameData(&self, ctx: &Context, srcVolume: String, srcPath: String, fi: FileInfo, dstVolume: String, dstPath: String, opts: RenameOptions) -> Result<RenameDataResp>;

    // File operations.
    async fn ListDir(&self, ctx: &Context, origvolume: String, volume: String, dirPath: String, count: isize) -> Result<Vec<String>>;
    async fn ReadFile(&self, ctx: &Context, volume: String, path: String, offset: i64, buf: &mut [u8], verifier: Option<&mut BitrotVerifier>) -> Result<i64>;
    async fn AppendFile(&self, ctx: &Context, volume: String, path: String, buf: Vec<u8>) -> Result<()>;
    async fn CreateFile(&self, ctx: &Context, origvolume: String, olume: String, path: String, size: i64, reader: &mut (dyn AsyncRead + Unpin + Send)) -> Result<()>;
    async fn ReadFileStream(&self, ctx: &Context, volume: String, path: String, offset: i64, length: i64) -> Result<Box<dyn AsyncRead + Unpin + Send>>;
    async fn RenameFile(&self, ctx: &Context, srcVolume: String, srcPath: String, dstVolume: String, dstPath: String) -> Result<()>;
    async fn RenamePart(&self, ctx: &Context, srcVolume: String, srcPath: String, dstVolume: String, dstPath: String, meta: Vec<u8>, skipParent: String) -> Result<()>;
    async fn CheckParts(&self, ctx: &Context, volume: String, path: String, fi: FileInfo) -> Result<Box<CheckPartsResp>>;
    async fn Delete(&self, ctx: &Context, volume: String, path: String, opts: DeleteOptions) -> Result<()>;
    async fn VerifyFile(&self, ctx: &Context, volume: String, path: String, fi: FileInfo) -> Result<Box<CheckPartsResp>>;
    async fn StatInfoFile(&self, ctx: &Context, volume: String, path: String, glob: bool) -> Result<Vec<StatInfo>>;
    async fn ReadParts(&self, ctx: &Context, bucket: String, partMetaPaths: Vec<String>) -> Result<Vec<Option<Box<ObjectPartInfo>>>>;
    async fn CleanAbandonedData(&self, ctx: &Context, volume: String, path: String) -> Result<()>;

    // Write all data, syncs the data to disk.
    // Should be used for smaller payloads.
    async fn WriteAll(&self, ctx: &Context, volume: String, path: String, b: Vec<u8>) -> Result<()>;

    // Read all.
    async fn ReadAll(&self, ctx: &Context, volume: String, path: String) -> Result<Vec<u8>>;
    fn GetDiskLoc(&self) -> (isize, isize, isize); // Retrieve location indexes.

    // Go type assertion `disk.(*xlStorageDiskIDCheck)`: an implementation that wants to be found by
    // concrete type returns `Some(self)`; the default is "not that type".
    fn as_any_arc(self: Arc<Self>) -> Option<Arc<dyn std::any::Any + Send + Sync>> {
        None
    }
}
