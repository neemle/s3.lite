use super::*;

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
pub(super) struct Node {
    pub(super) pool: Arc<ReplicationPool>,
    pub(super) worker: SharedQueue<Box<dyn ReplicationWorkerOperation>>,
}

pub(super) fn node(objects: Arc<SourceObjects>, drive: Arc<BacklogDrive>) -> Node {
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
pub(super) async fn taken(node: &Node) -> Box<dyn ReplicationWorkerOperation> {
    tokio::time::timeout(Duration::from_secs(5), async { node.worker.receiver.lock().await.recv().await })
        .await
        .expect("the backlog on the drive was healed")
        .expect("a worker of the pool took the heal")
}
