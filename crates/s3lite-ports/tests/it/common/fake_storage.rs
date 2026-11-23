use s3lite_ports::ports::object::*;
use s3lite_ports::ports::storage::*;
use s3lite_admin_types as admin_types;
use s3lite_time::Timestamp;
use anyhow::{Result, anyhow};
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout;
use s3lite_kernel::domain::kernel::miscutil::ItemOrErr;
use s3lite_ports::cmd::engine_vocab::{ObjectLockState, RestoreRequestStatus};
use s3lite_ports::cmd::healing_tracker::HealingTracker;
use s3lite_ports::cmd::iam_cache::{IamCache, new_iam_cache};
use s3lite_ports::cmd::object_api_interface::{
    BucketOptions, DeleteBucketOptions, MakeBucketOptions, ObjectOptions, WalkOptions,
};
use s3lite_ports::cmd::warm_backend::{RemoteVersionID, WarmBackendGetOpts};
use s3lite_ports::ports::iam::{IAMStorageAPI, MappedPolicyKey};
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_types::cmd::{
    BucketInfo, CheckPartsResp, CompletePart, DataUsageInfo, DeleteOptions, DiskInfo,
    DiskInfoOptions, Endpoint, FileInfo, FileInfoVersions, HTTPRangeSpec, ListMultipartsInfo,
    ListObjectVersionsInfo, ListObjectsInfo, ListObjectsV2Info, ListPartsInfo, MultipartInfo,
    NewMultipartUploadResult, ObjectInfo, ObjectPartInfo, PartInfo, RawFileInfo, RenameDataResp,
    RenameOptions, StatInfo, StorageInfo, UpdateMetadataOpts, VolInfo,
};
use s3lite_types::reloc::erasure::{
    BitrotVerifier, CopyObjectPlan, HealObjectFn, HealthOptions, HealthResult, ObjectLockRequest,
    WalkDirOptions,
};
use s3lite_types::reloc::iam::{
    GroupInfo, IAMUserType, IamRevisionIndex, IamWatchEvent, MappedPolicy, MappedPolicyMap,
    PolicyDoc, UserIdentity, UsersSysType,
};
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete};
use s3lite_types::reloc::usage_cache::{DataUsageCache, DataUsageEntry};
use s3lite_types::reloc::xl_consts::ReadOptions;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, AsyncWrite};
use s3lite_etcd::cmd::Options;
use std::any::Any;
use s3lite_s3client::pkg::tags;
use crate::common::unsupported_ctx::unsupported;

// ---------------------------------------------------------------------------------------------------------------
// FakeStorage: a drive that keeps volumes and files in memory.
// ---------------------------------------------------------------------------------------------------------------
pub struct FakeStorage {
    pub name: String,
    pub id: Mutex<String>,
    pub loc: (isize, isize, isize),
    pub files: Mutex<BTreeMap<(String, String), Vec<u8>>>,
    pub vols: Mutex<Vec<String>>,
    pub deletes: Mutex<Vec<(String, String, bool)>>,
    /// `get_disk_id` fails with this message.
    pub id_error: Mutex<Option<String>>,
}

impl FakeStorage {
pub fn new(name: &str) -> Self {
        FakeStorage {
            name: name.to_string(),
            id: Mutex::new("drive-1".to_string()),
            loc: (0, 1, 2),
            files: Mutex::new(BTreeMap::new()),
            vols: Mutex::new(Vec::new()),
            deletes: Mutex::new(Vec::new()),
            id_error: Mutex::new(None),
        }
    }

pub fn file(&self, volume: &str, path: &str) -> Option<Vec<u8>> {
        self.files.lock().unwrap().get(&(volume.to_string(), path.to_string())).cloned()
    }
}

#[async_trait]
impl StorageAPI for FakeStorage {
    fn string(&self) -> String {
        self.name.clone()
    }
    fn is_online(&self) -> bool {
        true
    }
    fn last_conn(&self) -> Timestamp {
        Timestamp::default()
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
        if let Some(message) = self.id_error.lock().unwrap().clone() {
            return Err(anyhow!(message));
        }
        Ok(self.id.lock().unwrap().clone())
    }
    fn set_disk_id(&self, id: &str) {
        *self.id.lock().unwrap() = id.to_string();
    }
    fn healing(&self) -> Option<HealingTracker> {
        None
    }
    fn get_disk_loc(&self) -> (isize, isize, isize) {
        self.loc
    }
    async fn delete_versions(&self, ctx: &Ctx, volume: String, versions: Vec<FileInfoVersions>, options: DeleteOptions) -> Vec<Option<anyhow::Error>> {
        versions.iter().map(|_| None).collect()
    }
    async fn make_vol(&self, ctx: &Ctx, volume: String) -> Result<()> {
        self.vols.lock().unwrap().push(volume);
        Ok(())
    }
    async fn list_vols(&self, ctx: &Ctx) -> Result<Vec<VolInfo>> {
        Ok(self.vols.lock().unwrap().iter().map(|volume_name| VolInfo { name: volume_name.clone(), ..Default::default() }).collect())
    }
    async fn stat_vol(&self, ctx: &Ctx, volume: String) -> Result<VolInfo> {
        if self.vols.lock().unwrap().contains(&volume) {
            Ok(VolInfo { name: volume, ..Default::default() })
        } else {
            Err(anyhow!("volume not found: {volume}"))
        }
    }
    async fn delete_vol(&self, ctx: &Ctx, volume: String, force_delete: bool) -> Result<()> {
        self.vols.lock().unwrap().retain(|vol| *vol != volume);
        Ok(())
    }
    async fn delete(&self, ctx: &Ctx, volume: String, path: String, options: DeleteOptions) -> Result<()> {
        self.deletes.lock().unwrap().push((volume.clone(), path.clone(), options.recursive));
        match self.files.lock().unwrap().remove(&(volume, path)) {
            Some(_) => Ok(()),
            None => Err(anyhow!("file not found")),
        }
    }
    async fn write_all(&self, ctx: &Ctx, volume: String, path: String, bytes: Vec<u8>) -> Result<()> {
        self.files.lock().unwrap().insert((volume, path), bytes);
        Ok(())
    }
    async fn read_all(&self, ctx: &Ctx, volume: String, path: String) -> Result<Vec<u8>> {
        match self.files.lock().unwrap().get(&(volume.clone(), path.clone())) {
            Some(file_bytes) => Ok(file_bytes.clone()),
            None => Err(anyhow!("file not found: {volume}/{path}")),
        }
    }
    async fn disk_info(&self, ctx: &Ctx, options: DiskInfoOptions) -> Result<DiskInfo> {
        unsupported("DiskInfo")
    }
    async fn ns_scanner(&self, ctx: &Ctx, cache: DataUsageCache, options: NSScannerOpts) -> Result<DataUsageCache> {
        unsupported("NSScanner")
    }
    async fn make_vol_bulk(&self, ctx: &Ctx, volumes: Vec<String>) -> Result<()> {
        unsupported("MakeVolBulk")
    }
    async fn walk_dir(     &self,     ctx: &Ctx,     options: WalkDirOptions,     wr: &mut (dyn AsyncWrite + Unpin + Send),   ) -> Result<()> {
        unsupported("WalkDir")
    }
    async fn delete_version(&self, ctx: &Ctx, path: StoragePath, file_info: FileInfo, del: DeleteVersionOpts) -> Result<()> {
        unsupported("DeleteVersion")
    }
    async fn delete_bulk(&self, ctx: &Ctx, volume: String, paths: Vec<String>) -> Result<()> {
        unsupported("DeleteBulk")
    }
    async fn write_metadata(&self, ctx: &Ctx, origvolume: String, path: StoragePath, file_info: FileInfo) -> Result<()> {
        unsupported("WriteMetadata")
    }
    async fn update_metadata(&self, ctx: &Ctx, path: StoragePath, file_info: FileInfo, options: UpdateMetadataOpts)     -> Result<()> {
        unsupported("UpdateMetadata")
    }
    async fn read_version(&self, ctx: &Ctx, loc: VersionLoc, options: ReadOptions) -> Result<FileInfo> {
        unsupported("ReadVersion")
    }
    async fn read_xl(&self, ctx: &Ctx, volume: String, path: String, read_data: bool) -> Result<RawFileInfo> {
        unsupported("ReadXL")
    }
    async fn rename_data(     &self,     ctx: &Ctx,     mv: RenameMove,     file_info: FileInfo,     options: RenameOptions,   ) -> Result<RenameDataResp> {
        unsupported("RenameData")
    }
    async fn list_dir(&self, ctx: &Ctx, origvolume: String, directory: StoragePath, count: isize) -> Result<Vec<String>> {
        unsupported("ListDir")
    }
    async fn read_file(     &self,     ctx: &Ctx,     path: StoragePath,     destination: FileSlice<'_>,     verifier: Option<&mut BitrotVerifier>,   ) -> Result<i64> {
        unsupported("ReadFile")
    }
    async fn append_file(&self, ctx: &Ctx, volume: String, path: String, buffer: Vec<u8>) -> Result<()> {
        unsupported("AppendFile")
    }
    async fn create_file(&self, ctx: &Ctx, origvolume: String, path: StoragePath, source: FileSource<'_>) -> Result<()> {
        unsupported("CreateFile")
    }
    async fn read_file_stream(     &self,     ctx: &Ctx,     path: StoragePath,     offset: i64,     length: i64,   ) -> Result<Box<dyn AsyncRead + Unpin + Send>> {
        unsupported("ReadFileStream")
    }
    async fn rename_file(&self, ctx: &Ctx, mv: RenameMove) -> Result<()> {
        unsupported("RenameFile")
    }
    async fn rename_part(&self, ctx: &Ctx, mv: RenameMove, metadata: Vec<u8>, skip_parent: String) -> Result<()> {
        unsupported("RenamePart")
    }
    async fn check_parts(     &self,     ctx: &Ctx,     volume: String,     path: String,     file_info: FileInfo,   ) -> Result<Box<CheckPartsResp>> {
        unsupported("CheckParts")
    }
    async fn verify_file(     &self,     ctx: &Ctx,     volume: String,     path: String,     file_info: FileInfo,   ) -> Result<Box<CheckPartsResp>> {
        unsupported("VerifyFile")
    }
    async fn stat_info_file(&self, ctx: &Ctx, volume: String, path: String, glob: bool) -> Result<Vec<StatInfo>> {
        unsupported("StatInfoFile")
    }
    async fn read_parts(     &self,     ctx: &Ctx,     bucket: String,     part_meta_paths: Vec<String>,   ) -> Result<Vec<Option<Box<ObjectPartInfo>>>> {
        unsupported("ReadParts")
    }
    async fn clean_abandoned_data(&self, ctx: &Ctx, volume: String, path: String) -> Result<()> {
        unsupported("CleanAbandonedData")
    }
}
