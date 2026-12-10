use super::*;

pub(super) const BUCKET: &str = "photos";
pub(super) const RESET: &str = "reset-1";
/// The instant before which the resyncs of these tests copy the objects of a bucket.
const BEFORE: i64 = 1_700_000_000;
/// A version small enough for the regular workers of the pool.
const SIZE: i64 = 7;
/// The two report objects the Veeam SOS-API keeps in a bucket; they are never replicated.
pub(super) const VEEAM_REPORTS: [&str; 2] = [".system-d26a9498-cb7c-4a87-a44a-8ae204f5ba6c/system.xml", ".system-d26a9498-cb7c-4a87-a44a-8ae204f5ba6c/capacity.xml"];

/// The instant a version of these tests was written.
pub(super) fn stamp() -> Timestamp {
    Timestamp::from_unix(BEFORE, 0).expect("a date inside the range of a timestamp")
}

/// The instant after which the resync of these tests leaves a version alone.
pub(super) fn after() -> Timestamp {
    Timestamp::from_unix(BEFORE + 86_400, 0).expect("a date inside the range of a timestamp")
}

/// The resync file of a bucket: the only object the status of a resync is written to.
fn resync_file(bucket: &str) -> String {
    pathx::join(&[BUCKET_META_PREFIX, bucket, REPLICATION_DIR, RESYNC_FILE_NAME])
}

/// The replication rule of these tests: one rule for `ARN` selecting every object of `BUCKET`, with
/// the delete marker and the versioned delete switch of the s3.lite rule.
pub(super) fn rule(markers: &str, deletes: &str) -> replication::Config {
    replication::Config {
        rules: vec![replication::Rule {
            id: "reports".into(),
            status: replication::ENABLED.into(),
            priority: 1,
            delete_marker_replication: replication::DeleteMarkerReplication { status: markers.into() },
            delete_replication: replication::DeleteReplication { status: deletes.into() },
            destination: replication::Destination { bucket: "replica-bucket".into(), arn: ARN.into(), ..Default::default() },
            ..Default::default()
        }],
        ..Default::default()
    }
}

/// The same rule switched off: it selects nothing.
pub(super) fn disabled_rule() -> replication::Config {
    replication::Config {
        rules: vec![replication::Rule { id: "reports".into(), status: replication::DISABLED.into(), priority: 1, destination: replication::Destination { bucket: "replica-bucket".into(), arn: ARN.into(), ..Default::default() }, ..Default::default() }],
        ..Default::default()
    }
}

/// The version a heal is asked about: `status` is what the version reports for itself, `internal`
/// the per target trace of the same.
pub(super) fn version(status: &str, internal: &str) -> ObjectInfo {
    ObjectInfo {
        bucket: BUCKET.into(),
        name: OBJECT.into(),
        version_id: VERSION.into(),
        size: SIZE,
        mod_time: stamp(),
        replication_status: replication::StatusType(status.into()),
        replication_status_internal: internal.into(),
        ..Default::default()
    }
}

/// The configuration a heal is asked with: the rule of `BUCKET` and its one remote target, which is
/// resyncing nothing.
pub(super) fn held(markers: &str, deletes: &str) -> ReplicationConfig {
    ReplicationConfig { config: Some(rule(markers, deletes)), remotes: Some(admin_types::BucketTargets { targets: vec![admin_types::BucketTarget { arn: ARN.into(), ..Default::default() }], ..Default::default() }) }
}

/// The same configuration while the target resyncs everything written before `before`.
pub(super) fn resynced(markers: &str, deletes: &str, before: Timestamp) -> ReplicationConfig {
    ReplicationConfig { config: Some(rule(markers, deletes)), remotes: Some(admin_types::BucketTargets { targets: vec![admin_types::BucketTarget { arn: ARN.into(), reset_id: RESET.into(), reset_before_date: before, ..Default::default() }], ..Default::default() }) }
}

/// The process of a heal test: the configuration and the one reachable target of `BUCKET`, and a
/// pool whose only worker queue belongs to the test.
pub(super) struct Heal {
    pub(super) app: &'static AppState,
    pub(super) objects: Arc<SourceObjects>,
    pub(super) pool: Arc<ReplicationPool>,
    pub(super) registry: Arc<BucketTargetSys>,
    pub(super) stats: Arc<ReplicationStats>,
    pub(super) worker: SharedQueue<Box<dyn ReplicationWorkerOperation>>,
}

pub(super) fn heal_with(configs: BucketConfigs) -> Heal {
    let (app, _notices) = app_with_events();
    with_bucket_configs(app, configs);
    let objects = Arc::new(SourceObjects::default());
    app.infra.objects.svc_set(Some(objects.clone() as Arc<dyn ObjectLayer>));
    let registry = with_replication_state(app);
    let (silent, _wire) = planned(Vec::new());
    registry.arn_remotes_map.lock().insert(ARN.to_string(), ArnTarget { client: Some(Arc::new(silent)), ..Default::default() });
    let sizing = PoolSizing { workers: 0, failed_workers: 0, max_workers: 4, max_l_workers: 1, priority: "auto".into() };
    let stats_ctx = Ctx::background().child();
    stats_ctx.cancel();
    let stats = new_replication_stats(app, &stats_ctx, objects.clone() as Arc<dyn ObjectLayer>);
    let pool = Arc::new_cyclic(|me| ReplicationPool::new(Ctx::background(), objects.clone() as Arc<dyn ObjectLayer>, &sizing, stats.clone(), app, me.clone()));
    let worker = SharedQueue::new(4);
    pool.workers.write().push(worker.sender.clone());
    app.repl.replication_pool.set(Some(pool.clone() as Arc<dyn ReplicationPoolHandle>));
    Heal { app, objects, pool, registry, stats, worker }
}

pub(super) fn heal(config: replication::Config) -> Heal {
    heal_with(BucketConfigs::with_replication(BUCKET, config))
}

impl Heal {
    /// The replication of one version a worker took, when the heal queued one.
    pub(super) async fn taken_object(&self) -> Option<ReplicateObjectInfo> {
        let taken = self.worker.receiver.lock().await.try_recv().ok()?;
        taken.as_any().downcast_ref::<ReplicateObjectInfo>().cloned()
    }

    /// The replicated delete a worker took, when the heal queued one.
    pub(super) async fn taken_delete(&self) -> Option<DeletedObjectReplicationInfo> {
        let taken = self.worker.receiver.lock().await.try_recv().ok()?;
        taken.as_any().downcast_ref::<DeletedObjectReplicationInfo>().cloned()
    }

    /// Nothing at all reached the queues of the pool.
    pub(super) async fn nothing_is_queued(&self) {
        assert!(self.worker.receiver.lock().await.try_recv().is_err(), "no task reached a worker of the pool");
        assert!(self.pool.mrf_replica.receiver.lock().await.try_recv().is_err(), "and nothing fell back to the backlog of the failed objects");
    }

    /// The node starts reporting the replication counters of its pool, as the replication background does.
    pub(super) fn publish_stats(&self) {
        self.app.repl.replication_stats.svc_set(Some(self.stats.clone() as Arc<dyn ReplicationStatsHandle>));
    }
}

#[test]
fn the_status_of_a_resync_about_to_start_is_pending_for_its_bucket_and_reset() {
    let options = ResyncOpts { bucket: BUCKET.into(), arn: ARN.into(), resync_id: RESET.into(), resync_before: stamp() };
    let status = pending_resync_status(&options);
    assert_eq!((status.resync_id.as_str(), status.bucket.as_str()), (RESET, BUCKET), "the resync is known by its reset and its bucket");
    assert_eq!(status.resync_status, RESYNC_PENDING, "the run has not started yet");
    assert_eq!(status.resync_before_date, stamp(), "the date that selects the objects of the run is kept");
    assert!(status.start_time > Timestamp::default(), "the status is stamped with the instant the resync was asked for");
    assert_eq!((status.failed_count, status.failed_size, status.replicated_count, status.replicated_size), (0, 0, 0, 0), "nothing has been copied yet");
}

#[tokio::test]
async fn a_bucket_that_never_had_a_resync_loads_an_empty_status_of_the_current_version() {
    let objects = Arc::new(SourceObjects::default());
    let status = load_bucket_resync_metadata(&Ctx::background(), BUCKET, objects.clone() as Arc<dyn ObjectLayer>).await.expect("a bucket without a resync file has an empty status");
    assert_eq!(status.version, RESYNC_META_VERSION, "the empty status is of the version this node writes");
    assert_eq!((status.id, status.targets_map.len()), (0, 0), "no target of the bucket was ever resynced");
    let file = resync_file(BUCKET);
    let reads = objects.reads.lock().unwrap();
    assert_eq!(reads.len(), 1, "the status of a bucket is read from exactly one object");
    assert_eq!(reads[0], format!("{}|{file}|", objects.sys_dirs().meta()), "the status of a bucket is read from its resync file, at no particular version of it");
    drop(reads);
    assert!(objects.body_of(&file).is_none(), "a status that is not there is never written");
}

#[tokio::test]
async fn the_resync_status_a_node_saves_is_the_status_it_reads_back() {
    let objects = Arc::new(SourceObjects::default());
    let ctx = Ctx::background();
    let mut status = new_bucket_resync_status(BUCKET);
    status.id = 3;
    status.targets_map.insert(
        ARN.into(),
        TargetReplicationResyncStatus {
            resync_id: RESET.into(),
            resync_status: RESYNC_STARTED,
            resync_before_date: stamp(),
            start_time: stamp(),
            last_update: stamp(),
            failed_count: 2,
            failed_size: 11,
            replicated_count: 5,
            replicated_size: 70,
            bucket: BUCKET.into(),
            object: OBJECT.into(),
            ..Default::default()
        },
    );
    save_resync_status(&ctx, BUCKET, &status, objects.clone() as Arc<dyn ObjectLayer>).await.expect("the status of a resync is written to the drive");
    let file = resync_file(BUCKET);
    let written = objects.body_of(&file).expect("the status reached the drive");
    assert_eq!(&written[..4], &[RESYNC_META_FORMAT as u8, 0, RESYNC_META_VERSION as u8, 0], "the file starts with the format and the version of the status");
    objects.store(ObjectInfo { name: file.clone(), ..Default::default() }, &written);
    let read = load_bucket_resync_metadata(&ctx, BUCKET, objects.clone() as Arc<dyn ObjectLayer>).await.expect("what the node wrote is a status it can read back");
    assert_eq!((read.version, read.id), (RESYNC_META_VERSION, 3));
    let target = &read.targets_map[ARN];
    assert_eq!((target.resync_id.as_str(), target.resync_status, target.bucket.as_str(), target.object.as_str()), (RESET, RESYNC_STARTED, BUCKET, OBJECT), "the run and the last object it reached");
    assert_eq!((target.resync_before_date, target.start_time, target.last_update), (stamp(), stamp(), stamp()), "every date of the run survives");
    assert_eq!((target.failed_count, target.failed_size, target.replicated_count, target.replicated_size), (2, 11, 5, 70), "and so do its counts");
}

#[tokio::test]
async fn a_resync_file_that_cannot_be_read_is_reported_instead_of_an_empty_status() {
    let objects = Arc::new(SourceObjects::default());
    objects.unreadable.lock().unwrap().insert(resync_file(BUCKET));
    let error = load_bucket_resync_metadata(&Ctx::background(), BUCKET, objects.clone() as Arc<dyn ObjectLayer>).await.unwrap_err().to_string();
    assert!(error.contains("the source version cannot be read"), "the read failure is what the caller hears, not an empty status: {error}");
}

#[tokio::test]
async fn a_version_written_at_no_time_is_never_healed() {
    let node = heal(rule(replication::ENABLED, ""));
    queue_replication_heal(node.app, &Ctx::background(), BUCKET, ObjectInfo { mod_time: Timestamp::default(), ..version("FAILED", &format!("{ARN}=FAILED;")) }, 0).await;
    node.nothing_is_queued().await;
}

#[tokio::test]
async fn a_bucket_whose_replication_configuration_cannot_be_read_is_never_healed() {
    let node = heal_with(BucketConfigs { unreadable: vec![BUCKET.into()], ..Default::default() });
    queue_replication_heal(node.app, &Ctx::background(), BUCKET, version("FAILED", &format!("{ARN}=FAILED;")), 0).await;
    node.nothing_is_queued().await;
}

#[tokio::test]
async fn the_heal_of_a_bucket_asks_the_node_for_its_remote_targets() {
    let node = heal(rule(replication::ENABLED, ""));
    node.registry.targets_map.lock().insert(BUCKET.into(), vec![admin_types::BucketTarget { arn: ARN.into(), ..Default::default() }]);
    queue_replication_heal(node.app, &Ctx::background(), BUCKET, version("FAILED", &format!("{ARN}=FAILED;")), 1).await;
    let task = node.taken_object().await.expect("the failed version is queued with the targets the node knows");
    assert_eq!(task.event_type, REPLICATE_HEAL);
    assert_eq!((task.retry_count, task.size), (1, SIZE));
}

#[tokio::test]
async fn a_failed_version_is_queued_for_the_heal_of_the_failed_objects() {
    let node = heal(rule(replication::ENABLED, ""));
    let info = enqueue_replication_heal_in(node.app, &Ctx::background(), version("FAILED", &format!("{ARN}=FAILED;")), held(replication::ENABLED, ""), 2).await;
    assert_eq!((info.name.as_str(), info.bucket.as_str(), info.version_id.as_str()), (OBJECT, BUCKET, VERSION));
    assert_eq!(info.op_type, replication::HEAL_REPLICATION_TYPE);
    assert_eq!(info.target_statuses[ARN], *replication::FAILED, "the heal keeps what each target already did with the version");
    let task = node.taken_object().await.expect("a failed version is healed again");
    assert_eq!(task.event_type, REPLICATE_HEAL);
    assert_eq!(task.op_type, replication::HEAL_REPLICATION_TYPE);
    assert_eq!((task.name.as_str(), task.bucket.as_str(), task.version_id.as_str(), task.retry_count), (OBJECT, BUCKET, VERSION, 2));
    node.nothing_is_queued().await;
}

#[tokio::test]
async fn an_unreplicated_version_of_a_resynced_target_is_queued_as_an_existing_object() {
    let node = heal(rule(replication::ENABLED, ""));
    let info = enqueue_replication_heal_in(node.app, &Ctx::background(), version("", ""), resynced(replication::ENABLED, "", after()), 0).await;
    assert!(info.existing_obj_resync.must_resync_target(ARN), "the reset of the target asks for everything written before its date");
    let task = node.taken_object().await.expect("an existing object of a resynced target is copied");
    assert_eq!(task.op_type, replication::EXISTING_OBJECT_REPLICATION_TYPE, "the task says it replicates an object that was already there");
    assert_eq!(task.event_type, REPLICATE_EXISTING);
    node.nothing_is_queued().await;
}

#[tokio::test]
async fn a_replicated_version_that_no_target_asks_for_again_is_reported_but_not_queued() {
    let node = heal(rule(replication::ENABLED, ""));
    let info = enqueue_replication_heal_in(node.app, &Ctx::background(), version("COMPLETED", &format!("{ARN}=COMPLETED;")), held(replication::ENABLED, ""), 0).await;
    assert_eq!(info.replication_status, *replication::COMPLETED);
    assert_eq!(info.op_type, replication::HEAL_REPLICATION_TYPE, "the heal still reports what it made of the version");
    assert!(!info.existing_obj_resync.must_resync(), "no target of the bucket asked for this version again");
    node.nothing_is_queued().await;
}
