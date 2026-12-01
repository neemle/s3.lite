use super::*;
use anyhow::Result;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::objnames::DELETED_BUCKETS_PREFIX;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::cmd::healing_tracker::HealingTracker;
use s3lite_ports::ports::storage::*;
use s3lite_time::Timestamp;
use s3lite_types::cmd::*;
use s3lite_types::reloc::erasure::{BitrotVerifier, WalkDirOptions};
use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_types::reloc::xl_consts::ReadOptions;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncWrite};

#[path = "volume_quorum_tests.rs"]
mod volume_quorum_tests;

struct VolumeDisk {
    volumes: Result<Vec<VolInfo>, StorageError>,
    deleted: Result<HashMap<String, Option<VolInfo>>, StorageError>,
    info: Option<Result<DiskInfo, StorageError>>,
}

#[async_trait::async_trait]
impl StorageAPI for VolumeDisk {
    async fn list_vols(&self, _: &Ctx) -> Result<Vec<VolInfo>> {
        Ok(self.volumes.clone()?)
    }

    async fn list_dir(&self, _: &Ctx, _: String, directory: StoragePath, count: isize) -> Result<Vec<String>> {
        assert_eq!(directory.volume, SysDirs::standard().meta());
        assert_eq!(directory.path, path_join(&[BUCKET_META_PREFIX, DELETED_BUCKETS_PREFIX]));
        assert_eq!(count, -1);
        Ok(self
            .deleted
            .as_ref()
            .map_err(Clone::clone)?
            .keys()
            .map(|name| format!("{name}/"))
            .collect())
    }

    async fn stat_vol(&self, _: &Ctx, path: String) -> Result<VolInfo> {
        let directory = path_join(&[SysDirs::standard().meta(), BUCKET_META_PREFIX, DELETED_BUCKETS_PREFIX]);
        let name = path
            .strip_prefix(&format!("{directory}/"))
            .unwrap()
            .trim_end_matches('/');
        self.deleted
            .as_ref()
            .map_err(Clone::clone)?
            .get(name)
            .cloned()
            .flatten()
            .ok_or_else(|| StorageError::VolumeNotFound.into())
    }

    fn string(&self) -> String {
        unreachable!("a volume listing does not call string")
    }
    fn is_online(&self) -> bool {
        unreachable!("a volume listing does not call is_online")
    }
    fn last_conn(&self) -> Timestamp {
        unreachable!("a volume listing does not call last_conn")
    }
    fn is_local(&self) -> bool {
        unreachable!("a volume listing does not call is_local")
    }
    fn hostname(&self) -> String {
        unreachable!("a volume listing does not call hostname")
    }
    fn endpoint(&self) -> Endpoint {
        unreachable!("a volume listing does not call endpoint")
    }
    fn close(&self) -> Result<()> {
        unreachable!("a volume listing does not call close")
    }
    fn get_disk_id(&self) -> Result<String> {
        unreachable!("a volume listing does not call get_disk_id")
    }
    fn set_disk_id(&self, _: &str) {
        unreachable!("a volume listing does not call set_disk_id")
    }
    fn healing(&self) -> Option<HealingTracker> {
        unreachable!("a volume listing does not call healing")
    }
    async fn disk_info(&self, _: &Ctx, _: DiskInfoOptions) -> Result<DiskInfo> {
        Ok(self.info.as_ref().expect("the test provides disk info").clone()?)
    }
    async fn ns_scanner(&self, _: &Ctx, _: DataUsageCache, _: NSScannerOpts) -> Result<DataUsageCache> {
        unreachable!("a volume listing does not call ns_scanner")
    }
    async fn make_vol(&self, _: &Ctx, _: String) -> Result<()> {
        unreachable!("a volume listing does not call make_vol")
    }
    async fn make_vol_bulk(&self, _: &Ctx, _: Vec<String>) -> Result<()> {
        unreachable!("a volume listing does not call make_vol_bulk")
    }
    async fn delete_vol(&self, _: &Ctx, _: String, _: bool) -> Result<()> {
        unreachable!("a volume listing does not call delete_vol")
    }
    async fn walk_dir(&self, _: &Ctx, _: WalkDirOptions, _: &mut (dyn AsyncWrite + Unpin + Send)) -> Result<()> {
        unreachable!("a volume listing does not call walk_dir")
    }
    async fn delete_version(&self, _: &Ctx, _: StoragePath, _: FileInfo, _: DeleteVersionOpts) -> Result<()> {
        unreachable!("a volume listing does not call delete_version")
    }
    async fn delete_versions(
        &self,
        _: &Ctx,
        _: String,
        _: Vec<FileInfoVersions>,
        _: DeleteOptions,
    ) -> Vec<Option<anyhow::Error>> {
        unreachable!("a volume listing does not call delete_versions")
    }
    async fn delete_bulk(&self, _: &Ctx, _: String, _: Vec<String>) -> Result<()> {
        unreachable!("a volume listing does not call delete_bulk")
    }
    async fn write_metadata(&self, _: &Ctx, _: String, _: StoragePath, _: FileInfo) -> Result<()> {
        unreachable!("a volume listing does not call write_metadata")
    }
    async fn update_metadata(&self, _: &Ctx, _: StoragePath, _: FileInfo, _: UpdateMetadataOpts) -> Result<()> {
        unreachable!("a volume listing does not call update_metadata")
    }
    async fn read_version(&self, _: &Ctx, _: VersionLoc, _: ReadOptions) -> Result<FileInfo> {
        unreachable!("a volume listing does not call read_version")
    }
    async fn read_xl(&self, _: &Ctx, _: String, _: String, _: bool) -> Result<RawFileInfo> {
        unreachable!("a volume listing does not call read_xl")
    }
    async fn rename_data(&self, _: &Ctx, _: RenameMove, _: FileInfo, _: RenameOptions) -> Result<RenameDataResp> {
        unreachable!("a volume listing does not call rename_data")
    }
    async fn read_file(
        &self,
        _: &Ctx,
        _: StoragePath,
        _: FileSlice<'_>,
        _: Option<&mut BitrotVerifier>,
    ) -> Result<i64> {
        unreachable!("a volume listing does not call read_file")
    }
    async fn append_file(&self, _: &Ctx, _: String, _: String, _: Vec<u8>) -> Result<()> {
        unreachable!("a volume listing does not call append_file")
    }
    async fn create_file(&self, _: &Ctx, _: String, _: StoragePath, _: FileSource<'_>) -> Result<()> {
        unreachable!("a volume listing does not call create_file")
    }
    async fn read_file_stream(
        &self,
        _: &Ctx,
        _: StoragePath,
        _: i64,
        _: i64,
    ) -> Result<Box<dyn AsyncRead + Unpin + Send>> {
        unreachable!("a volume listing does not call read_file_stream")
    }
    async fn rename_file(&self, _: &Ctx, _: RenameMove) -> Result<()> {
        unreachable!("a volume listing does not call rename_file")
    }
    async fn rename_part(&self, _: &Ctx, _: RenameMove, _: Vec<u8>, _: String) -> Result<()> {
        unreachable!("a volume listing does not call rename_part")
    }
    async fn check_parts(&self, _: &Ctx, _: String, _: String, _: FileInfo) -> Result<Box<CheckPartsResp>> {
        unreachable!("a volume listing does not call check_parts")
    }
    async fn delete(&self, _: &Ctx, _: String, _: String, _: DeleteOptions) -> Result<()> {
        unreachable!("a volume listing does not call delete")
    }
    async fn verify_file(&self, _: &Ctx, _: String, _: String, _: FileInfo) -> Result<Box<CheckPartsResp>> {
        unreachable!("a volume listing does not call verify_file")
    }
    async fn stat_info_file(&self, _: &Ctx, _: String, _: String, _: bool) -> Result<Vec<StatInfo>> {
        unreachable!("a volume listing does not call stat_info_file")
    }
    async fn read_parts(&self, _: &Ctx, _: String, _: Vec<String>) -> Result<Vec<Option<Box<ObjectPartInfo>>>> {
        unreachable!("a volume listing does not call read_parts")
    }
    async fn clean_abandoned_data(&self, _: &Ctx, _: String, _: String) -> Result<()> {
        unreachable!("a volume listing does not call clean_abandoned_data")
    }
    async fn write_all(&self, _: &Ctx, _: String, _: String, _: Vec<u8>) -> Result<()> {
        unreachable!("a volume listing does not call write_all")
    }
    async fn read_all(&self, _: &Ctx, _: String, _: String) -> Result<Vec<u8>> {
        unreachable!("a volume listing does not call read_all")
    }
    fn get_disk_loc(&self) -> (isize, isize, isize) {
        unreachable!("a volume listing does not call get_disk_loc")
    }
}

fn volume(name: &str) -> VolInfo {
    VolInfo {
        name: name.into(),
        created: Timestamp::from_secs_nanos(1_700_000_000, 0),
        ..Default::default()
    }
}

#[tokio::test]
async fn deleted_bucket_names_match_live_bucket_keys_after_listing_directories() {
    let sys_dirs = SysDirs::standard();
    let live_drive = VolumeDisk {
        volumes: Ok(vec![volume("records"), volume(sys_dirs.meta())]),
        deleted: Err(StorageError::FileNotFound),
        info: None,
    };
    let deleted_drive = VolumeDisk {
        volumes: Ok(Vec::new()),
        deleted: Ok(HashMap::from([
            ("records".into(), Some(volume("old-path"))),
            ("vanished".into(), None),
        ])),
        info: None,
    };
    let disks: [Option<Arc<dyn StorageAPI>>; 3] = [Some(Arc::new(live_drive)), Some(Arc::new(deleted_drive)), None];
    let live = dashmap::DashMap::new();
    let deleted = dashmap::DashMap::new();
    let ctx = Ctx::background();
    list_all_buckets(&ctx, &disks, &live, 1, &sys_dirs).await.unwrap();
    list_deleted_buckets(&ctx, &disks, &deleted, 1, &sys_dirs)
        .await
        .unwrap();

    let live_bucket = live.get("records").unwrap();
    assert!(!live.contains_key(sys_dirs.meta()));
    let tombstone = deleted
        .get(&live_bucket.name)
        .expect("a live bucket on another drive retains its deletion timestamp");
    assert_eq!(tombstone.name, "records");
    assert_eq!(tombstone.created, volume("records").created);
    assert_eq!(deleted.len(), 1);
}
