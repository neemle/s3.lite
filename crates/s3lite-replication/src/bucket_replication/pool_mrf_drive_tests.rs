//! The file of the failed replications that a node keeps on its own drives: what it writes there,
//! what it reads back, and what the backlog it reads heals at its targets.
use super::*;
use crate::admin_types;
use crate::bucket_replication::bucket_config_doubles_tests::{BucketConfigs, with_bucket_configs};
use crate::bucket_replication::object_doubles_tests::{SourceObjects, with_replication_state};
use crate::bucket_replication::pool_sizing::PoolSizing;
use crate::bucket_replication::target_workflow_tests::{ARN, app_with_events, planned};
use crate::internal::bucket::replication;
use crate::prelude::*;
use crate::*;
use anyhow::Result;
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::healing_tracker::HealingTracker;
use s3lite_ports::ports::storage::{DeleteVersionOpts, FileSlice, FileSource, NSScannerOpts, RenameMove, StorageAPI, StoragePath, VersionLoc};
use s3lite_time::Timestamp;
use s3lite_types::cmd::{CheckPartsResp, DeleteOptions, DiskInfo, DiskInfoOptions, Endpoint, FileInfo, FileInfoVersions, ObjectPartInfo, RawFileInfo, RenameDataResp, RenameOptions, StatInfo, StorageError, UpdateMetadataOpts, VolInfo};
use s3lite_types::reloc::erasure::{BitrotVerifier, WalkDirOptions};
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_types::reloc::xl_consts::ReadOptions;
use std::collections::HashMap;
use std::io::Cursor;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite};

const BUCKET: &str = "photos";
const OBJECT: &str = "year/report.csv";
const VERSION: &str = "00000000-0000-4000-8000-000000000001";
/// The instant a version of these tests was written.
const BEFORE: i64 = 1_700_000_000;

fn stamp() -> Timestamp {
    Timestamp::from_unix(BEFORE, 0).expect("a date inside the range of a timestamp")
}

/// The replication rule of `BUCKET`: one enabled rule for `ARN`, whose delete markers replicate too.
fn rule() -> replication::Config {
    replication::Config {
        rules: vec![replication::Rule {
            id: "reports".into(),
            status: replication::ENABLED.into(),
            priority: 1,
            delete_marker_replication: replication::DeleteMarkerReplication { status: replication::ENABLED.into() },
            destination: replication::Destination { bucket: "replica-bucket".into(), arn: ARN.into(), ..Default::default() },
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn entry(version: &str, retry_count: i32) -> MRFReplicateEntry {
    MRFReplicateEntry { bucket: BUCKET.to_string(), object: OBJECT.to_string(), version_id: version.to_string(), retry_count, sz: 7, ..Default::default() }
}

/// The backlog of one failed version, keyed as the node keys it.
fn backlog(version: &str) -> HashMap<String, MRFReplicateEntry> {
    let mut entries = HashMap::new();
    entries.insert(version.to_string(), entry(version, 1));
    entries
}

/// The bytes of a backlog file: the header of the format and the version, then the entries.
fn backlog_file(entries: &HashMap<String, MRFReplicateEntry>) -> Vec<u8> {
    let stored = MRFReplicateEntries { entries: entries.clone(), version: MRF_META_VERSION };
    let mut bytes = vec![0u8; 4];
    bytes[0..2].copy_from_slice(&(MRF_META_FORMAT as u16).to_le_bytes());
    bytes[2..4].copy_from_slice(&(MRF_META_VERSION as u16).to_le_bytes());
    bytes.extend_from_slice(&stored.marshal_msg(Vec::new()).unwrap());
    bytes
}

/// A version of `BUCKET` whose replication is still waiting at the target.
fn version(status: &str) -> ObjectInfo {
    ObjectInfo {
        bucket: BUCKET.into(),
        name: OBJECT.into(),
        version_id: VERSION.into(),
        size: 7,
        mod_time: stamp(),
        replication_status: replication::StatusType(status.into()),
        ..Default::default()
    }
}

/// One drive of this node, kept in memory: it holds the bytes written to it under their volume and
/// path, which is all the backlog of failed replications asks of a drive.
#[derive(Default)]
struct BacklogDrive {
    /// The bytes this drive holds, by volume and path.
    files: Mutex<HashMap<(String, String), Vec<u8>>>,
    /// Every file this drive took, as `volume|path`.
    writes: Mutex<Vec<String>>,
    /// Every file this drive was asked to remove, as `volume|path`.
    removes: Mutex<Vec<String>>,
    /// Set when the next read of this drive must fail instead of answering.
    unreadable: AtomicBool,
    /// How many writes this drive must refuse before it takes one again.
    refusing: AtomicUsize,
}

impl BacklogDrive {
    fn holds(&self, volume: &str, path: &str) -> Option<Vec<u8>> {
        self.files.lock().unwrap().get(&(volume.to_string(), path.to_string())).cloned()
    }

    fn put(&self, volume: &str, path: &str, bytes: Vec<u8>) {
        self.files.lock().unwrap().insert((volume.to_string(), path.to_string()), bytes);
    }
}

#[async_trait]
impl StorageAPI for BacklogDrive {
    async fn create_file(&self, _: &Ctx, original: String, path: StoragePath, source: FileSource<'_>) -> Result<()> {
        assert!(original.is_empty(), "the backlog of a node is written in place");
        if self.refusing.load(Ordering::SeqCst) > 0 {
            self.refusing.fetch_sub(1, Ordering::SeqCst);
            return Err(StorageError::DiskFull.into());
        }
        let mut bytes = Vec::new();
        source.reader.read_to_end(&mut bytes).await?;
        self.writes.lock().unwrap().push(format!("{}|{}", path.volume, path.path));
        self.files.lock().unwrap().insert((path.volume, path.path), bytes);
        Ok(())
    }

    async fn read_file_stream(&self, _: &Ctx, path: StoragePath, offset: i64, length: i64) -> Result<Box<dyn AsyncRead + Unpin + Send>> {
        assert_eq!((offset, length), (0, -1), "the whole file of the backlog is read at once");
        if self.unreadable.swap(false, Ordering::SeqCst) {
            return Err(anyhow::anyhow!("the drive does not answer"));
        }
        let bytes = self.files.lock().unwrap().get(&(path.volume, path.path)).cloned().ok_or(StorageError::FileNotFound)?;
        Ok(Box::new(Cursor::new(bytes)))
    }

    async fn delete(&self, _: &Ctx, volume: String, path: String, options: DeleteOptions) -> Result<()> {
        assert!(!options.recursive, "one file of the backlog is taken away, not a tree");
        self.removes.lock().unwrap().push(format!("{volume}|{path}"));
        if self.files.lock().unwrap().remove(&(volume, path)).is_none() {
            return Err(StorageError::FileNotFound.into());
        }
        Ok(())
    }

    fn string(&self) -> String {
        panic!("unexpected backlog drive call: string");
    }
    fn is_online(&self) -> bool {
        panic!("unexpected backlog drive call: is_online");
    }
    fn last_conn(&self) -> Timestamp {
        panic!("unexpected backlog drive call: last_conn");
    }
    fn is_local(&self) -> bool {
        panic!("unexpected backlog drive call: is_local");
    }
    fn hostname(&self) -> String {
        panic!("unexpected backlog drive call: hostname");
    }
    fn endpoint(&self) -> Endpoint {
        panic!("unexpected backlog drive call: endpoint");
    }
    fn close(&self) -> Result<()> {
        panic!("unexpected backlog drive call: close");
    }
    fn get_disk_id(&self) -> Result<String> {
        panic!("unexpected backlog drive call: get_disk_id");
    }
    fn set_disk_id(&self, _id: &str) {
        panic!("unexpected backlog drive call: set_disk_id");
    }
    fn healing(&self) -> Option<HealingTracker> {
        panic!("unexpected backlog drive call: healing");
    }
    async fn disk_info(&self, _ctx: &Ctx, _options: DiskInfoOptions) -> Result<DiskInfo> {
        panic!("unexpected backlog drive call: disk_info");
    }
    async fn ns_scanner(&self, _ctx: &Ctx, _cache: DataUsageCache, _options: NSScannerOpts) -> Result<DataUsageCache> {
        panic!("unexpected backlog drive call: ns_scanner");
    }
    async fn make_vol(&self, _ctx: &Ctx, _volume: String) -> Result<()> {
        panic!("unexpected backlog drive call: make_vol");
    }
    async fn make_vol_bulk(&self, _ctx: &Ctx, _volumes: Vec<String>) -> Result<()> {
        panic!("unexpected backlog drive call: make_vol_bulk");
    }
    async fn list_vols(&self, _ctx: &Ctx) -> Result<Vec<VolInfo>> {
        panic!("unexpected backlog drive call: list_vols");
    }
    async fn stat_vol(&self, _ctx: &Ctx, _volume: String) -> Result<VolInfo> {
        panic!("unexpected backlog drive call: stat_vol");
    }
    async fn delete_vol(&self, _ctx: &Ctx, _volume: String, _force_delete: bool) -> Result<()> {
        panic!("unexpected backlog drive call: delete_vol");
    }
    async fn walk_dir(
        &self,
        _ctx: &Ctx,
        _options: WalkDirOptions,
        _wr: &mut (dyn AsyncWrite + Unpin + Send),
    ) -> Result<()> {
        panic!("unexpected backlog drive call: walk_dir");
    }
    async fn delete_version(
        &self,
        _ctx: &Ctx,
        _path: StoragePath,
        _file_info: FileInfo,
        _del: DeleteVersionOpts,
    ) -> Result<()> {
        panic!("unexpected backlog drive call: delete_version");
    }
    async fn delete_versions(
        &self,
        _ctx: &Ctx,
        _volume: String,
        _versions: Vec<FileInfoVersions>,
        _options: DeleteOptions,
    ) -> Vec<Option<anyhow::Error>> {
        panic!("unexpected backlog drive call: delete_versions");
    }
    async fn delete_bulk(&self, _ctx: &Ctx, _volume: String, _paths: Vec<String>) -> Result<()> {
        panic!("unexpected backlog drive call: delete_bulk");
    }
    async fn write_metadata(
        &self,
        _ctx: &Ctx,
        _origvolume: String,
        _path: StoragePath,
        _file_info: FileInfo,
    ) -> Result<()> {
        panic!("unexpected backlog drive call: write_metadata");
    }
    async fn update_metadata(
        &self,
        _ctx: &Ctx,
        _path: StoragePath,
        _file_info: FileInfo,
        _options: UpdateMetadataOpts,
    ) -> Result<()> {
        panic!("unexpected backlog drive call: update_metadata");
    }
    async fn read_version(&self, _ctx: &Ctx, _loc: VersionLoc, _options: ReadOptions) -> Result<FileInfo> {
        panic!("unexpected backlog drive call: read_version");
    }
    async fn read_xl(&self, _ctx: &Ctx, _volume: String, _path: String, _read_data: bool) -> Result<RawFileInfo> {
        panic!("unexpected backlog drive call: read_xl");
    }
    async fn rename_data(
        &self,
        _ctx: &Ctx,
        _mv: RenameMove,
        _file_info: FileInfo,
        _options: RenameOptions,
    ) -> Result<RenameDataResp> {
        panic!("unexpected backlog drive call: rename_data");
    }
    async fn list_dir(
        &self,
        _ctx: &Ctx,
        _origvolume: String,
        _directory: StoragePath,
        _count: isize,
    ) -> Result<Vec<String>> {
        panic!("unexpected backlog drive call: list_dir");
    }
    async fn read_file(
        &self,
        _ctx: &Ctx,
        _path: StoragePath,
        _destination: FileSlice<'_>,
        _verifier: Option<&mut BitrotVerifier>,
    ) -> Result<i64> {
        panic!("unexpected backlog drive call: read_file");
    }
    async fn append_file(&self, _ctx: &Ctx, _volume: String, _path: String, _buffer: Vec<u8>) -> Result<()> {
        panic!("unexpected backlog drive call: append_file");
    }
    async fn rename_file(&self, _ctx: &Ctx, _mv: RenameMove) -> Result<()> {
        panic!("unexpected backlog drive call: rename_file");
    }
    async fn rename_part(&self, _ctx: &Ctx, _mv: RenameMove, _metadata: Vec<u8>, _skip_parent: String) -> Result<()> {
        panic!("unexpected backlog drive call: rename_part");
    }
    async fn check_parts(
        &self,
        _ctx: &Ctx,
        _volume: String,
        _path: String,
        _file_info: FileInfo,
    ) -> Result<Box<CheckPartsResp>> {
        panic!("unexpected backlog drive call: check_parts");
    }
    async fn verify_file(
        &self,
        _ctx: &Ctx,
        _volume: String,
        _path: String,
        _file_info: FileInfo,
    ) -> Result<Box<CheckPartsResp>> {
        panic!("unexpected backlog drive call: verify_file");
    }
    async fn stat_info_file(&self, _ctx: &Ctx, _volume: String, _path: String, _glob: bool) -> Result<Vec<StatInfo>> {
        panic!("unexpected backlog drive call: stat_info_file");
    }
    async fn read_parts(
        &self,
        _ctx: &Ctx,
        _bucket: String,
        _part_meta_paths: Vec<String>,
    ) -> Result<Vec<Option<Box<ObjectPartInfo>>>> {
        panic!("unexpected backlog drive call: read_parts");
    }
    async fn clean_abandoned_data(&self, _ctx: &Ctx, _volume: String, _path: String) -> Result<()> {
        panic!("unexpected backlog drive call: clean_abandoned_data");
    }
    async fn write_all(&self, _ctx: &Ctx, _volume: String, _path: String, _bytes: Vec<u8>) -> Result<()> {
        panic!("unexpected backlog drive call: write_all");
    }
    async fn read_all(&self, _ctx: &Ctx, _volume: String, _path: String) -> Result<Vec<u8>> {
        panic!("unexpected backlog drive call: read_all");
    }
    fn get_disk_loc(&self) -> (isize, isize, isize) {
        panic!("unexpected backlog drive call: get_disk_loc");
    }
}

/// A node whose only drive is `drive`: its object layer is `objects`, its replication pool is the one
/// the process knows, and its only worker queue belongs to the test.
struct Node {
    pool: Arc<ReplicationPool>,
    worker: SharedQueue<Box<dyn ReplicationWorkerOperation>>,
}

fn node(objects: Arc<SourceObjects>, drive: Arc<BacklogDrive>) -> Node {
    let (app, _notices) = app_with_events();
    with_bucket_configs(app, BucketConfigs::with_replication(BUCKET, rule()));
    app.infra.objects.svc_set(Some(objects.clone() as Arc<dyn ObjectLayer>));
    let registry = with_replication_state(app);
    registry.targets_map.lock().insert(BUCKET.to_string(), vec![admin_types::BucketTarget { arn: ARN.into(), endpoint: "replica.example.test".into(), secure: true, ..Default::default() }]);
    let (silent, _wire) = planned(Vec::new());
    registry.arn_remotes_map.lock().insert(ARN.to_string(), ArnTarget { client: Some(Arc::new(silent)), ..Default::default() });
    app.infra.drives.replace_map(HashMap::from([("disk-1".to_string(), drive.clone() as Arc<dyn StorageAPI>)]));
    let sizing = PoolSizing { workers: 0, failed_workers: 0, max_workers: 4, max_l_workers: 1, priority: "auto".into() };
    let stats_ctx = Ctx::background().child();
    stats_ctx.cancel();
    let stats = new_replication_stats(app, &stats_ctx, objects.clone() as Arc<dyn ObjectLayer>);
    let pool = Arc::new_cyclic(|me| ReplicationPool::new(Ctx::background(), objects.clone() as Arc<dyn ObjectLayer>, &sizing, stats, app, me.clone()));
    let worker = SharedQueue::new(4);
    pool.workers.write().push(worker.sender.clone());
    app.repl.replication_pool.set(Some(pool.clone() as Arc<dyn ReplicationPoolHandle>));
    Node { pool, worker }
}

/// Waits for the task a worker of the pool took, which the healing of a backlog hands over in a task
/// of its own.
async fn taken(node: &Node) -> Box<dyn ReplicationWorkerOperation> {
    tokio::time::timeout(Duration::from_secs(5), async { node.worker.receiver.lock().await.recv().await })
        .await
        .expect("the backlog on the drive was healed")
        .expect("a worker of the pool took the heal")
}

#[tokio::test]
async fn the_backlog_of_a_node_is_written_to_its_drive_and_read_back_from_it() {
    let drive = Arc::new(BacklogDrive::default());
    let node = node(Arc::new(SourceObjects::default()), drive.clone());
    let (volume, path) = node.pool.mrf_location();

    node.pool.save_mrf_entries(&Ctx::background(), &backlog(VERSION)).await;

    assert_eq!(*drive.writes.lock().unwrap(), vec![format!("{volume}|{path}")], "one file per save, in the system metadata of the drive");
    let written = drive.holds(&volume, &path).expect("the backlog of the node is on its drive");
    let mut head = vec![0u8; 4];
    head[0..2].copy_from_slice(&(MRF_META_FORMAT as u16).to_le_bytes());
    head[2..4].copy_from_slice(&(MRF_META_VERSION as u16).to_le_bytes());
    assert_eq!(&written[0..4], &head[..], "the file starts with the format and the version this node reads");

    let read_back = node.pool.load_mrf().await;
    assert_eq!(read_back.version, MRF_META_VERSION, "the version of the file is kept");
    let kept = read_back.entries.get(VERSION).expect("the version of the entry is its key");
    assert_eq!((kept.bucket.as_str(), kept.object.as_str(), kept.retry_count), (BUCKET, OBJECT, 1), "the entry comes back as it was written");
    assert_eq!(*drive.removes.lock().unwrap(), vec![format!("{volume}|{path}")], "the file is taken away once it has been read");
    assert!(drive.holds(&volume, &path).is_none(), "so the same version is never healed twice");
    node.pool.ctx.cancel();
}

#[tokio::test]
async fn a_drive_that_refuses_the_backlog_leaves_the_node_without_one() {
    let drive = Arc::new(BacklogDrive::default());
    drive.refusing.store(1, Ordering::SeqCst);
    let node = node(Arc::new(SourceObjects::default()), drive.clone());
    let (volume, path) = node.pool.mrf_location();

    node.pool.save_mrf_entries(&Ctx::background(), &backlog(VERSION)).await;

    assert!(drive.writes.lock().unwrap().is_empty(), "a drive that refuses the file wrote nothing");
    assert!(drive.holds(&volume, &path).is_none(), "so the node has no backlog file on it");
    assert_eq!(node.pool.stats.mrf_stats.last_failed_count.load(Ordering::SeqCst), 1, "the node still reports the entries it tried to save");
    node.pool.ctx.cancel();
}

#[tokio::test]
async fn a_drive_that_does_not_answer_holds_no_backlog_for_the_node() {
    let drive = Arc::new(BacklogDrive::default());
    let node = node(Arc::new(SourceObjects::default()), drive.clone());
    let (volume, path) = node.pool.mrf_location();
    drive.put(&volume, &path, backlog_file(&backlog(VERSION)));
    drive.unreadable.store(true, Ordering::SeqCst);

    assert!(node.pool.load_mrf().await.entries.is_empty(), "a drive that cannot be read is no backlog");
    assert!(drive.holds(&volume, &path).is_some(), "the file stays on the drive for the next look");
    assert!(drive.removes.lock().unwrap().is_empty(), "a drive that did not answer is not asked to remove anything");
    node.pool.ctx.cancel();
}

#[tokio::test]
async fn a_backlog_file_this_node_cannot_read_is_left_on_the_drive() {
    let drive = Arc::new(BacklogDrive::default());
    let node = node(Arc::new(SourceObjects::default()), drive.clone());
    let (volume, path) = node.pool.mrf_location();
    drive.put(&volume, &path, b"not a backlog file at all".to_vec());

    assert!(node.pool.load_mrf().await.entries.is_empty(), "bytes this node cannot read are no backlog");
    assert!(drive.holds(&volume, &path).is_some(), "a file this node cannot read is not taken away");
    assert!(drive.removes.lock().unwrap().is_empty(), "and nothing is removed from the drive");
    node.pool.ctx.cancel();
}

#[tokio::test]
async fn the_backlog_of_a_drive_is_healed_for_the_version_the_source_still_holds() {
    let objects = Arc::new(SourceObjects::default());
    objects.store(version("PENDING"), b"report");
    let drive = Arc::new(BacklogDrive::default());
    let node = node(objects.clone(), drive.clone());
    let (volume, path) = node.pool.mrf_location();

    node.pool.save_mrf_entries(&Ctx::background(), &backlog(VERSION)).await;
    assert_eq!(drive.writes.lock().unwrap().len(), 1, "the failed version was written to the drive");

    node.pool.queue_mrf_heal().await;

    let taken = taken(&node).await;
    let healed = taken.as_any().downcast_ref::<ReplicateObjectInfo>().expect("the heal of a version is a replication of that version");
    assert_eq!((healed.bucket.as_str(), healed.name.as_str(), healed.version_id.as_str()), (BUCKET, OBJECT, VERSION), "the version on the drive is the version healed");
    assert_eq!(healed.event_type, REPLICATE_HEAL, "a version whose replication failed is healed, not copied as a new one");
    assert_eq!(healed.retry_count, 1, "the retry the backlog kept is carried to the worker");
    assert_eq!(*objects.lookups.lock().unwrap(), vec![format!("{BUCKET}|{OBJECT}|{VERSION}")], "the source is asked whether it still holds the version");
    assert_eq!(*drive.removes.lock().unwrap(), vec![format!("{volume}|{path}")], "the file of the backlog is taken away once it has been read");
    node.pool.ctx.cancel();
}

#[tokio::test]
async fn a_failed_marker_the_source_refuses_with_a_405_is_still_healed() {
    let objects = Arc::new(SourceObjects::default());
    let mut marker = version("PENDING");
    marker.delete_marker = true;
    objects.store(marker, b"");
    objects.refused_markers.lock().unwrap().insert(OBJECT.to_string());
    let drive = Arc::new(BacklogDrive::default());
    let node = node(objects.clone(), drive.clone());

    node.pool.save_mrf_entries(&Ctx::background(), &backlog(VERSION)).await;
    node.pool.queue_mrf_heal().await;

    let taken = taken(&node).await;
    let deleted = taken.as_any().downcast_ref::<DeletedObjectReplicationInfo>().expect("the heal of a delete marker is a replicated delete");
    assert_eq!(deleted.deleted_object.delete_marker_version_id, VERSION, "the marker still missing at the target is named");
    assert_eq!(deleted.event_type, REPLICATE_HEAL_DELETE, "a marker is healed as a delete, not as a version");
    node.pool.ctx.cancel();
}

#[tokio::test]
async fn a_stop_this_node_cannot_read_at_the_moment_does_not_drop_a_failed_object() {
    let drive = Arc::new(BacklogDrive::default());
    let node = node(Arc::new(SourceObjects::default()), drive);
    node.pool.mrf_stop.sender.try_send(()).unwrap();
    let stop_is_locked = node.pool.mrf_stop.receiver.lock().await;

    node.pool.queue_mrf_save(entry(VERSION, 1));
    drop(stop_is_locked);

    let kept = node.pool.mrf_save.receiver.lock().await.try_recv().expect("the entry reached the backlog although the stop could not be read");
    assert_eq!(kept.version_id, VERSION);
    assert_eq!(node.pool.stats.mrf_stats.total_dropped_count.load(Ordering::SeqCst), 0, "an entry that is queued is never counted as dropped");
    node.pool.ctx.cancel();
}
