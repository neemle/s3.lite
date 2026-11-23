//! A drive of a script: it is faulty (its disk info fails with `FaultyDisk`) or healthy, and a number of calls are waiting on
//! it. Every other call is outside what the tests ask of a drive and ends the test.
use anyhow::anyhow;
use async_trait::async_trait;
use s3lite_ports::cmd::healing_tracker::HealingTracker;
use s3lite_ports::ports::storage::{DeleteVersionOpts, NSScannerOpts, RenameMove, StorageAPI, VersionLoc};
use s3lite_services::cmd::{read_parts, rename_data};
use s3lite_types::cmd::{
    CheckPartsResp, DeleteOptions, DiskInfo, DiskInfoOptions, FileInfo, FileInfoVersions,
    ObjectPartInfo, RawFileInfo, RenameDataResp, RenameOptions, StatInfo, UpdateMetadataOpts,
    VolInfo, endpoint,
};
use s3lite_types::cmd::endpoint::Endpoint;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::prelude::Result;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::{FileSlice, FileSource, StoragePath};
use s3lite_types::reloc::erasure::{BitrotVerifier, WalkDirOptions};
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_types::reloc::xl_consts::ReadOptions;
use tokio::io::{AsyncRead, AsyncWrite};

/// Gives a few bytes, then fails as a connection that the other end reset does.
struct ResettingReader {
    sent: bool,
}

impl AsyncRead for ResettingReader {
    fn poll_read(mut self: std::pin::Pin<&mut Self>, _cx: &mut std::task::Context<'_>, buffer: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        if self.sent {
            return std::task::Poll::Ready(Err(std::io::Error::from(std::io::ErrorKind::ConnectionReset)));
        }
        self.sent = true;
        buffer.put_slice(b"some bytes");
        std::task::Poll::Ready(Ok(()))
    }
}

pub(crate) struct ScriptedDrive {
    name: String,
    faulty: bool,
    waiting: u32,
    stream_resets: bool,
}

impl ScriptedDrive {
    pub(crate) fn faulty(name: &str, waiting: u32) -> ScriptedDrive {
        ScriptedDrive { name: name.to_string(), faulty: true, waiting, stream_resets: false }
    }

    pub(crate) fn healthy(name: &str, waiting: u32) -> ScriptedDrive {
        ScriptedDrive { name: name.to_string(), faulty: false, waiting, stream_resets: false }
    }

    /// A healthy drive whose read streams give some bytes and then fail as a connection that was reset does.
    pub(crate) fn with_resetting_streams(name: &str) -> ScriptedDrive {
        ScriptedDrive { stream_resets: true, ..ScriptedDrive::healthy(name, 0) }
    }
}

#[async_trait::async_trait]
impl StorageAPI for ScriptedDrive {
    fn string(&self) -> String {
        self.name.clone()
    }
    fn is_online(&self) -> bool {
        true
    }
    fn last_conn(&self) -> s3lite_time::Timestamp {
        s3lite_time::Timestamp::default()
    }
    fn is_local(&self) -> bool {
        true
    }
    fn hostname(&self) -> String {
        String::new()
    }
    fn endpoint(&self) -> Endpoint {
        Endpoint { url: s3lite_urlkit::URL { path: self.name.clone(), ..Default::default() }, is_local: true, ..Default::default() }
    }
    fn close(&self) -> Result<()> {
        Ok(())
    }
    fn get_disk_id(&self) -> Result<String> {
        Ok(String::new())
    }
    fn set_disk_id(&self, _id: &str) {}
    fn healing(&self) -> Option<HealingTracker> {
        None
    }
    fn get_disk_loc(&self) -> (isize, isize, isize) {
        (0, 0, 0)
    }
    fn waiting_calls(&self) -> u32 {
        self.waiting
    }
    async fn disk_info(&self, _ctx: &Ctx, _options: DiskInfoOptions) -> Result<DiskInfo> {
        if self.faulty {
            return Err(StorageError::FaultyDisk.into());
        }
        Ok(DiskInfo { endpoint: self.name.clone(), ..Default::default() })
    }
    async fn walk_dir(&self, _ctx: &Ctx, _options: WalkDirOptions, _wr: &mut (dyn AsyncWrite + Unpin + Send)) -> Result<()> {
        unreachable!("the test does not ask for walk_dir")
    }
    async fn read_file(&self, _ctx: &Ctx, _path: StoragePath, _destination: FileSlice<'_>, _verifier: Option<&mut BitrotVerifier>) -> Result<i64> {
        unreachable!("the test does not ask for read_file")
    }
    async fn create_file(&self, _ctx: &Ctx, _origvolume: String, _path: StoragePath, _source: FileSource<'_>) -> Result<()> {
        unreachable!("the test does not ask for create_file")
    }
    async fn read_file_stream(&self, _ctx: &Ctx, _path: StoragePath, _offset: i64, _length: i64) -> Result<Box<dyn AsyncRead + Unpin + Send>> {
        assert!(self.stream_resets, "the test does not ask for read_file_stream");
        Ok(Box::new(ResettingReader { sent: false }))
    }
    async fn delete_versions(&self, _ctx: &Ctx, _volume: String, _versions: Vec<FileInfoVersions>, _options: DeleteOptions) -> Vec<Option<anyhow::Error>> {
        unreachable!("the test does not ask for delete_versions")
    }
    async fn read_parts(&self, _ctx: &Ctx, _bucket: String, _part_meta_paths: Vec<String>) -> Result<Vec<Option<Box<ObjectPartInfo>>>> {
        unreachable!("the test does not ask for read_parts")
    }
    async fn ns_scanner(&self, _ctx: &Ctx, _cache: DataUsageCache, _options: NSScannerOpts) -> Result<DataUsageCache> {
        unreachable!("the test does not ask for ns_scanner")
    }
    async fn make_vol(&self, _ctx: &Ctx, _volume: String) -> Result<()> {
        unreachable!("the test does not ask for make_vol")
    }
    async fn make_vol_bulk(&self, _ctx: &Ctx, _volumes: Vec<String>) -> Result<()> {
        unreachable!("the test does not ask for make_vol_bulk")
    }
    async fn list_vols(&self, _ctx: &Ctx) -> Result<Vec<VolInfo>> {
        unreachable!("the test does not ask for list_vols")
    }
    async fn stat_vol(&self, _ctx: &Ctx, _volume: String) -> Result<VolInfo> {
        unreachable!("the test does not ask for stat_vol")
    }
    async fn delete_vol(&self, _ctx: &Ctx, _volume: String, _force_delete: bool) -> Result<()> {
        unreachable!("the test does not ask for delete_vol")
    }
    async fn delete_version(&self, _ctx: &Ctx, _path: StoragePath, _file_info: FileInfo, _del: DeleteVersionOpts) -> Result<()> {
        unreachable!("the test does not ask for delete_version")
    }
    async fn delete_bulk(&self, _ctx: &Ctx, _volume: String, _paths: Vec<String>) -> Result<()> {
        unreachable!("the test does not ask for delete_bulk")
    }
    async fn write_metadata(&self, _ctx: &Ctx, _origvolume: String, _path: StoragePath, _file_info: FileInfo) -> Result<()> {
        unreachable!("the test does not ask for write_metadata")
    }
    async fn update_metadata(&self, _ctx: &Ctx, _path: StoragePath, _file_info: FileInfo, _options: UpdateMetadataOpts) -> Result<()> {
        unreachable!("the test does not ask for update_metadata")
    }
    async fn read_version(&self, _ctx: &Ctx, _loc: VersionLoc, _options: ReadOptions) -> Result<FileInfo> {
        unreachable!("the test does not ask for read_version")
    }
    async fn read_xl(&self, _ctx: &Ctx, _volume: String, _path: String, _read_data: bool) -> Result<RawFileInfo> {
        unreachable!("the test does not ask for read_xl")
    }
    async fn rename_data(&self, _ctx: &Ctx, _mv: RenameMove, _file_info: FileInfo, _options: RenameOptions) -> Result<RenameDataResp> {
        unreachable!("the test does not ask for rename_data")
    }
    async fn list_dir(&self, _ctx: &Ctx, _origvolume: String, _directory: StoragePath, _count: isize) -> Result<Vec<String>> {
        unreachable!("the test does not ask for list_dir")
    }
    async fn append_file(&self, _ctx: &Ctx, _volume: String, _path: String, _buffer: Vec<u8>) -> Result<()> {
        unreachable!("the test does not ask for append_file")
    }
    async fn rename_file(&self, _ctx: &Ctx, _mv: RenameMove) -> Result<()> {
        unreachable!("the test does not ask for rename_file")
    }
    async fn rename_part(&self, _ctx: &Ctx, _mv: RenameMove, _metadata: Vec<u8>, _skip_parent: String) -> Result<()> {
        unreachable!("the test does not ask for rename_part")
    }
    async fn check_parts(&self, _ctx: &Ctx, _volume: String, _path: String, _file_info: FileInfo) -> Result<Box<CheckPartsResp>> {
        unreachable!("the test does not ask for check_parts")
    }
    async fn delete(&self, _ctx: &Ctx, _volume: String, _path: String, _options: DeleteOptions) -> Result<()> {
        unreachable!("the test does not ask for delete")
    }
    async fn verify_file(&self, _ctx: &Ctx, _volume: String, _path: String, _file_info: FileInfo) -> Result<Box<CheckPartsResp>> {
        unreachable!("the test does not ask for verify_file")
    }
    async fn stat_info_file(&self, _ctx: &Ctx, _volume: String, _path: String, _glob: bool) -> Result<Vec<StatInfo>> {
        unreachable!("the test does not ask for stat_info_file")
    }
    async fn clean_abandoned_data(&self, _ctx: &Ctx, _volume: String, _path: String) -> Result<()> {
        unreachable!("the test does not ask for clean_abandoned_data")
    }
    async fn write_all(&self, _ctx: &Ctx, _volume: String, _path: String, _bytes: Vec<u8>) -> Result<()> {
        unreachable!("the test does not ask for write_all")
    }
    async fn read_all(&self, _ctx: &Ctx, _volume: String, _path: String) -> Result<Vec<u8>> {
        unreachable!("the test does not ask for read_all")
    }
}
