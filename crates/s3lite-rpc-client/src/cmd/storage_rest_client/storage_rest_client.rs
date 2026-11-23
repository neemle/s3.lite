use crate::internal::http as xhttp;
use crate::internal::ioutil as xioutil;
use crate::pkg::net as xnet;
use s3lite_rpc_proto::cmd::{
    AuthTokenError, NsScannerOptions, NsScannerResp, STORAGE_REST_BITROT_ALGO,
    STORAGE_REST_BITROT_HASH, STORAGE_REST_COUNT, STORAGE_REST_DIR_PATH, STORAGE_REST_DISK_ID,
    STORAGE_REST_FILE_PATH, STORAGE_REST_GLOB, STORAGE_REST_HEALING,
    STORAGE_REST_INCL_FREE_VERSIONS, STORAGE_REST_LENGTH, STORAGE_REST_METHOD_APPEND_FILE,
    STORAGE_REST_METHOD_CLEAN_ABANDONED, STORAGE_REST_METHOD_CREATE_FILE,
    STORAGE_REST_METHOD_DELETE_BULK, STORAGE_REST_METHOD_DELETE_VERSIONS,
    STORAGE_REST_METHOD_HEALTH, STORAGE_REST_METHOD_READ_FILE,
    STORAGE_REST_METHOD_READ_FILE_STREAM, STORAGE_REST_METHOD_READ_PARTS,
    STORAGE_REST_METHOD_READ_VERSION, STORAGE_REST_METHOD_READ_XL,
    STORAGE_REST_METHOD_STAT_INFO_FILE, STORAGE_REST_METHOD_VERIFY_FILE, STORAGE_REST_OFFSET,
    STORAGE_REST_ORIG_VOLUME, STORAGE_REST_PREFIX, STORAGE_REST_TOTAL_VERSIONS,
    STORAGE_REST_VERSION, STORAGE_REST_VERSION_ID, STORAGE_REST_VOLUME,
};
use s3lite_types::cmd::{
    CheckPartsHandlerParams, CheckPartsResp, DeleteBulkReq, DeleteFileHandlerParams,
    DeleteOptions, DeleteVersionHandlerParams, DeleteVersionsErrsResp, DiskInfo, DiskInfoOptions,
    FileInfo, FileInfoVersions, ListDirResult, MetadataHandlerParams, ObjectPartInfo, RawFileInfo,
    ReadAllHandlerParams, ReadPartsReq, ReadPartsResp, RenameDataHandlerParams,
    RenameDataInlineHandlerParams, RenameDataResp, RenameFileHandlerParams, RenameOptions,
    RenamePartHandlerParams, StatInfo, UpdateMetadataOpts, VolInfo, WriteAllHandlerParams,
    new_rename_data_inline_handler_params,
};
use std::sync::{Arc, LazyLock};
use crate::internal::{cachevalue, grid, rest};
use crate::env::RpcClientHost;
use s3lite_types::cmd::endpoint::Endpoint;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::domain::types::typed_errors::{PeerError, RequestError};
use crate::prelude::Result;
use s3lite_errkit::WireCode;
use std::time::Duration;
use parking_lot::{Mutex, RwLock};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_ports::cmd::healing_tracker::HealingTracker;
use s3lite_ports::ports::storage::{
    DeleteVersionOpts, FileSlice, FileSource, NSScannerOpts, RenameMove, StoragePath, VersionLoc,
};
use s3lite_types::reloc::usage_cache::{DataUsageCache, DataUsageEntry};
use std::collections::HashMap;
use chrono::{DateTime, Utc};
use tokio::sync::mpsc;
use s3lite_types::reloc::erasure::{BitrotVerifier, WalkDirOptions};
use s3lite_types::reloc::xl_consts::ReadOptions;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_types::reloc::misc::EMPTY_DISK_ID;
use crate::cmd::storage_rest_client::storage_erase::erase_writer_lifetime;

// Abstracts a remote disk.
pub struct StorageRESTClient {
    pub endpoint: Endpoint,
    pub rest_client: Arc<rest::Client>,
    pub grid_conn: Arc<grid::Subroute>,
    pub disk_id: Arc<RwLock<String>>, // atomic.Pointer[string]

    pub disk_info_cache: Arc<cachevalue::Cache<DiskInfo>>,

    // What the client asks of its host process (drive timeout).
    pub host: Arc<dyn RpcClientHost>,
}

// NOTE(port): impl StorageAPI for storageRESTClient delegating to the inherent methods above (inherent methods win method
// resolution inside this impl, so the calls below do not recurse).
#[async_trait::async_trait]
impl s3lite_ports::cmd::storage_interface::StorageAPI for StorageRESTClient {
    fn string(&self) -> String {
        self.string()
    }
    fn is_online(&self) -> bool {
        self.is_online()
    }
    fn last_conn(&self) -> Timestamp {
        self.last_conn()
    }
    fn is_local(&self) -> bool {
        self.is_local()
    }
    fn hostname(&self) -> String {
        self.hostname()
    }
    fn endpoint(&self) -> Endpoint {
        self.endpoint()
    }
    fn close(&self) -> Result<()> {
        self.close()
    }
    fn get_disk_id(&self) -> Result<String> {
        self.get_disk_id()
    }
    fn set_disk_id(&self, id: &str) {
        self.set_disk_id(id)
    }
    fn healing(&self) -> Option<HealingTracker> {
        self.healing()
    }
    fn get_disk_loc(&self) -> (isize, isize, isize) {
        self.get_disk_loc()
    }

    async fn walk_dir(&self, ctx: &Ctx, options: WalkDirOptions, wr: &mut (dyn tokio::io::AsyncWrite + Unpin + Send)) -> Result<()> {
        self.walk_dir(ctx, options, erase_writer_lifetime(wr)).await
    }
    async fn disk_info(&self, ctx: &Ctx, options: DiskInfoOptions) -> Result<DiskInfo> {
        self.disk_info(ctx, options).await
    }
    async fn ns_scanner(&self, ctx: &Ctx, cache: DataUsageCache, options: NSScannerOpts) -> Result<DataUsageCache> {
        self.ns_scanner(ctx, cache, options).await
    }
    async fn make_vol(&self, ctx: &Ctx, volume: String) -> Result<()> {
        self.make_vol(ctx, volume).await
    }
    async fn make_vol_bulk(&self, ctx: &Ctx, volumes: Vec<String>) -> Result<()> {
        self.make_vol_bulk(ctx, volumes).await
    }
    async fn list_vols(&self, ctx: &Ctx) -> Result<Vec<VolInfo>> {
        self.list_vols(ctx).await
    }
    async fn stat_vol(&self, ctx: &Ctx, volume: String) -> Result<VolInfo> {
        self.stat_vol(ctx, volume).await
    }
    async fn delete_vol(&self, ctx: &Ctx, volume: String, force_delete: bool) -> Result<()> {
        self.delete_vol(ctx, volume, force_delete).await
    }
    async fn delete_version(&self, ctx: &Ctx, path: StoragePath, file_info: FileInfo, del: DeleteVersionOpts) -> Result<()> {
        self.delete_version(ctx, path, file_info.for_wire(self.host.meta_prefix()), del).await
    }
    async fn delete_versions(&self, ctx: &Ctx, volume: String, versions: Vec<FileInfoVersions>, options: DeleteOptions) -> Vec<Option<anyhow::Error>> {
        let wire = self.host.meta_prefix();
        let versions = versions.into_iter().map(|version| version.for_wire(wire)).collect();
        self.delete_versions(ctx, volume, versions, options).await
    }
    async fn delete_bulk(&self, ctx: &Ctx, volume: String, paths: Vec<String>) -> Result<()> {
        self.delete_bulk(ctx, volume, paths).await
    }
    async fn write_metadata(&self, ctx: &Ctx, origvolume: String, path: StoragePath, file_info: FileInfo) -> Result<()> {
        self.write_metadata(ctx, origvolume, path, file_info.for_wire(self.host.meta_prefix())).await
    }
    async fn update_metadata(&self, ctx: &Ctx, path: StoragePath, file_info: FileInfo, options: UpdateMetadataOpts) -> Result<()> {
        self.update_metadata(ctx, path, file_info.for_wire(self.host.meta_prefix()), options).await
    }
    async fn read_version(&self, ctx: &Ctx, loc: VersionLoc, options: ReadOptions) -> Result<FileInfo> {
        self.read_version(ctx, loc, options).await.map(FileInfo::from_wire)
    }
    async fn read_xl(&self, ctx: &Ctx, volume: String, path: String, read_data: bool) -> Result<RawFileInfo> {
        self.read_xl(ctx, volume, path, read_data).await
    }
    async fn rename_data(&self, ctx: &Ctx, mv: RenameMove, file_info: FileInfo, options: RenameOptions) -> Result<RenameDataResp> {
        self.rename_data(ctx, mv, file_info.for_wire(self.host.meta_prefix()), options).await
    }
    async fn list_dir(&self, ctx: &Ctx, origvolume: String, directory: StoragePath, count: isize) -> Result<Vec<String>> {
        self.list_dir(ctx, origvolume, directory, count).await
    }
    async fn read_file(&self, ctx: &Ctx, path: StoragePath, destination: FileSlice<'_>, verifier: Option<&mut BitrotVerifier>) -> Result<i64> {
        self.read_file(ctx, path, destination, verifier.map(|value| &*value)).await
    }
    async fn append_file(&self, ctx: &Ctx, volume: String, path: String, buffer: Vec<u8>) -> Result<()> {
        self.append_file(ctx, volume, path, buffer).await
    }
    async fn create_file(&self, ctx: &Ctx, origvolume: String, path: StoragePath, source: FileSource<'_>) -> Result<()> {
        self.create_file(ctx, origvolume, path, source).await
    }
    async fn read_file_stream(&self, ctx: &Ctx, path: StoragePath, offset: i64, length: i64) -> Result<Box<dyn AsyncRead + Unpin + Send>> {
        self.read_file_stream(ctx, path, offset, length).await
    }
    async fn rename_file(&self, ctx: &Ctx, mv: RenameMove) -> Result<()> {
        self.rename_file(ctx, mv).await
    }
    async fn rename_part(&self, ctx: &Ctx, mv: RenameMove, metadata: Vec<u8>, skip_parent: String) -> Result<()> {
        self.rename_part(ctx, mv, metadata, skip_parent).await
    }
    async fn check_parts(&self, ctx: &Ctx, volume: String, path: String, file_info: FileInfo) -> Result<Box<CheckPartsResp>> {
        self.check_parts(ctx, volume, path, file_info).await
    }
    async fn delete(&self, ctx: &Ctx, volume: String, path: String, options: DeleteOptions) -> Result<()> {
        self.delete(ctx, volume, path, options).await
    }
    async fn verify_file(&self, ctx: &Ctx, volume: String, path: String, file_info: FileInfo) -> Result<Box<CheckPartsResp>> {
        self.verify_file(ctx, volume, path, file_info).await
    }
    async fn stat_info_file(&self, ctx: &Ctx, volume: String, path: String, glob: bool) -> Result<Vec<StatInfo>> {
        self.stat_info_file(ctx, volume, path, glob).await
    }
    async fn read_parts(&self, ctx: &Ctx, bucket: String, part_meta_paths: Vec<String>) -> Result<Vec<Option<Box<ObjectPartInfo>>>> {
        self.read_parts(ctx, bucket, part_meta_paths).await
    }
    async fn clean_abandoned_data(&self, ctx: &Ctx, volume: String, path: String) -> Result<()> {
        self.clean_abandoned_data(ctx, volume, path).await
    }
    async fn write_all(&self, ctx: &Ctx, volume: String, path: String, bytes: Vec<u8>) -> Result<()> {
        self.write_all(ctx, volume, path, bytes).await
    }
    async fn read_all(&self, ctx: &Ctx, volume: String, path: String) -> Result<Vec<u8>> {
        self.read_all(ctx, volume, path).await
    }
}
