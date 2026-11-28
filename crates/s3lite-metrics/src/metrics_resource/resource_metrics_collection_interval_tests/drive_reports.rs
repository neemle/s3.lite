use super::{labelled, metric_of};
use crate::{
    AppState, DRIVE_SUBSYSTEM, RealtimeMetrics, TOTAL_BYTES, TOTAL_INODES, USED_BYTES, USED_INODES,
    collect_drive_metrics,
};
use anyhow::{Result, anyhow};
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
        RawFileInfo, RenameDataResp, RenameOptions, StatInfo, UpdateMetadataOpts, VolInfo,
    },
    reloc::{
        erasure::{BitrotVerifier, WalkDirOptions},
        usage_cache::DataUsageCache,
        xl_consts::ReadOptions,
    },
};
use std::{collections::HashMap, sync::Arc};
use tokio::io::{AsyncRead, AsyncWrite};

struct ResourceDrive(Option<DiskInfo>);

#[async_trait::async_trait]
impl StorageAPI for ResourceDrive {
    fn string(&self) -> String {
        panic!("resource metrics only read disk information")
    }

    fn is_online(&self) -> bool {
        panic!("resource metrics only read disk information")
    }

    fn last_conn(&self) -> Timestamp {
        panic!("resource metrics only read disk information")
    }

    fn is_local(&self) -> bool {
        panic!("resource metrics only read disk information")
    }

    fn hostname(&self) -> String {
        panic!("resource metrics only read disk information")
    }

    fn endpoint(&self) -> Endpoint {
        panic!("resource metrics only read disk information")
    }

    fn close(&self) -> Result<()> {
        panic!("resource metrics only read disk information")
    }

    fn get_disk_id(&self) -> Result<String> {
        panic!("resource metrics only read disk information")
    }

    fn set_disk_id(&self, _id: &str) {
        panic!("resource metrics only read disk information")
    }

    fn healing(&self) -> Option<HealingTracker> {
        panic!("resource metrics only read disk information")
    }

    async fn disk_info(&self, _: &Ctx, _: DiskInfoOptions) -> Result<DiskInfo> {
        self.0.clone().ok_or_else(|| anyhow!("drive disconnected"))
    }

    async fn ns_scanner(&self, _ctx: &Ctx, _cache: DataUsageCache, _options: NSScannerOpts) -> Result<DataUsageCache> {
        panic!("resource metrics only read disk information")
    }

    async fn make_vol(&self, _ctx: &Ctx, _volume: String) -> Result<()> {
        panic!("resource metrics only read disk information")
    }

    async fn make_vol_bulk(&self, _ctx: &Ctx, _volumes: Vec<String>) -> Result<()> {
        panic!("resource metrics only read disk information")
    }

    async fn list_vols(&self, _ctx: &Ctx) -> Result<Vec<VolInfo>> {
        panic!("resource metrics only read disk information")
    }

    async fn stat_vol(&self, _ctx: &Ctx, _volume: String) -> Result<VolInfo> {
        panic!("resource metrics only read disk information")
    }

    async fn delete_vol(&self, _ctx: &Ctx, _volume: String, _force_delete: bool) -> Result<()> {
        panic!("resource metrics only read disk information")
    }

    async fn walk_dir(
        &self,
        _ctx: &Ctx,
        _options: WalkDirOptions,
        _wr: &mut (dyn AsyncWrite + Unpin + Send),
    ) -> Result<()> {
        panic!("resource metrics only read disk information")
    }

    async fn delete_version(
        &self,
        _ctx: &Ctx,
        _path: StoragePath,
        _file_info: FileInfo,
        _del: DeleteVersionOpts,
    ) -> Result<()> {
        panic!("resource metrics only read disk information")
    }

    async fn delete_versions(
        &self,
        _ctx: &Ctx,
        _volume: String,
        _versions: Vec<FileInfoVersions>,
        _options: DeleteOptions,
    ) -> Vec<Option<anyhow::Error>> {
        panic!("resource metrics only read disk information")
    }

    async fn delete_bulk(&self, _ctx: &Ctx, _volume: String, _paths: Vec<String>) -> Result<()> {
        panic!("resource metrics only read disk information")
    }

    async fn write_metadata(
        &self,
        _ctx: &Ctx,
        _origvolume: String,
        _path: StoragePath,
        _file_info: FileInfo,
    ) -> Result<()> {
        panic!("resource metrics only read disk information")
    }

    async fn update_metadata(
        &self,
        _ctx: &Ctx,
        _path: StoragePath,
        _file_info: FileInfo,
        _options: UpdateMetadataOpts,
    ) -> Result<()> {
        panic!("resource metrics only read disk information")
    }

    async fn read_version(&self, _ctx: &Ctx, _loc: VersionLoc, _options: ReadOptions) -> Result<FileInfo> {
        panic!("resource metrics only read disk information")
    }

    async fn read_xl(&self, _ctx: &Ctx, _volume: String, _path: String, _read_data: bool) -> Result<RawFileInfo> {
        panic!("resource metrics only read disk information")
    }

    async fn rename_data(
        &self,
        _ctx: &Ctx,
        _mv: RenameMove,
        _file_info: FileInfo,
        _options: RenameOptions,
    ) -> Result<RenameDataResp> {
        panic!("resource metrics only read disk information")
    }

    async fn list_dir(
        &self,
        _ctx: &Ctx,
        _origvolume: String,
        _directory: StoragePath,
        _count: isize,
    ) -> Result<Vec<String>> {
        panic!("resource metrics only read disk information")
    }

    async fn read_file(
        &self,
        _ctx: &Ctx,
        _path: StoragePath,
        _destination: FileSlice<'_>,
        _verifier: Option<&mut BitrotVerifier>,
    ) -> Result<i64> {
        panic!("resource metrics only read disk information")
    }

    async fn append_file(&self, _ctx: &Ctx, _volume: String, _path: String, _buffer: Vec<u8>) -> Result<()> {
        panic!("resource metrics only read disk information")
    }

    async fn create_file(
        &self,
        _ctx: &Ctx,
        _origvolume: String,
        _path: StoragePath,
        _source: FileSource<'_>,
    ) -> Result<()> {
        panic!("resource metrics only read disk information")
    }

    async fn read_file_stream(
        &self,
        _ctx: &Ctx,
        _path: StoragePath,
        _offset: i64,
        _length: i64,
    ) -> Result<Box<dyn AsyncRead + Unpin + Send>> {
        panic!("resource metrics only read disk information")
    }

    async fn rename_file(&self, _ctx: &Ctx, _mv: RenameMove) -> Result<()> {
        panic!("resource metrics only read disk information")
    }

    async fn rename_part(&self, _ctx: &Ctx, _mv: RenameMove, _metadata: Vec<u8>, _skip_parent: String) -> Result<()> {
        panic!("resource metrics only read disk information")
    }

    async fn check_parts(
        &self,
        _ctx: &Ctx,
        _volume: String,
        _path: String,
        _file_info: FileInfo,
    ) -> Result<Box<CheckPartsResp>> {
        panic!("resource metrics only read disk information")
    }

    async fn delete(&self, _ctx: &Ctx, _volume: String, _path: String, _options: DeleteOptions) -> Result<()> {
        panic!("resource metrics only read disk information")
    }

    async fn verify_file(
        &self,
        _ctx: &Ctx,
        _volume: String,
        _path: String,
        _file_info: FileInfo,
    ) -> Result<Box<CheckPartsResp>> {
        panic!("resource metrics only read disk information")
    }

    async fn stat_info_file(&self, _ctx: &Ctx, _volume: String, _path: String, _glob: bool) -> Result<Vec<StatInfo>> {
        panic!("resource metrics only read disk information")
    }

    async fn read_parts(
        &self,
        _ctx: &Ctx,
        _bucket: String,
        _part_meta_paths: Vec<String>,
    ) -> Result<Vec<Option<Box<ObjectPartInfo>>>> {
        panic!("resource metrics only read disk information")
    }

    async fn clean_abandoned_data(&self, _ctx: &Ctx, _volume: String, _path: String) -> Result<()> {
        panic!("resource metrics only read disk information")
    }

    async fn write_all(&self, _ctx: &Ctx, _volume: String, _path: String, _bytes: Vec<u8>) -> Result<()> {
        panic!("resource metrics only read disk information")
    }

    async fn read_all(&self, _ctx: &Ctx, _volume: String, _path: String) -> Result<Vec<u8>> {
        panic!("resource metrics only read disk information")
    }

    fn get_disk_loc(&self) -> (isize, isize, isize) {
        panic!("resource metrics only read disk information")
    }
}

#[tokio::test]
async fn capacity_and_inode_metrics_include_only_drives_with_readable_info() {
    let app = AppState::new();
    let primary: Arc<dyn StorageAPI> = Arc::new(ResourceDrive(Some(DiskInfo {
        endpoint: "primary".into(),
        total: 4096,
        used: 1024,
        used_inodes: 32,
        free_inodes: 96,
        ..Default::default()
    })));
    let disconnected: Arc<dyn StorageAPI> = Arc::new(ResourceDrive(None));
    app.infra.drives.replace_map(HashMap::from([
        ("primary".into(), primary),
        ("disconnected".into(), disconnected),
    ]));

    collect_drive_metrics(&app, &RealtimeMetrics::default()).await;
    let labels = labelled("drive", "primary");
    for (name, value) in [
        (USED_BYTES, 1024.0),
        (TOTAL_BYTES, 4096.0),
        (USED_INODES, 32.0),
        (TOTAL_INODES, 128.0),
    ] {
        assert_eq!(metric_of(&app.tele, &DRIVE_SUBSYSTEM, &name, &labels).current, value);
    }
    let metrics = app.tele.resource_metrics_map.read();
    assert_eq!(metrics[&DRIVE_SUBSYSTEM].len(), 4);
}
