//! The healing of one version: the resync status a node keeps for a bucket, and the task the heal
//! of a version hands to the pool of workers.
use super::*;
use crate::admin_types;
use crate::bucket_replication::bucket_config_doubles_tests::{BucketConfigs, with_bucket_configs};
use crate::bucket_replication::object_doubles_tests::{SourceObjects, with_replication_state};
use crate::bucket_replication::pool_sizing::PoolSizing;
use crate::bucket_replication::resync_replication::pending_resync_status;
use crate::bucket_replication::target_workflow_tests::{ARN, OBJECT, VERSION, app_with_events, planned};
use crate::domain::kernel::pathx;
use crate::internal::bucket::replication;
use crate::internal::http as xhttp;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::Arc;

const BUCKET: &str = "photos";
const RESET: &str = "reset-1";
/// The instant before which the resyncs of these tests copy the objects of a bucket.
const BEFORE: i64 = 1_700_000_000;
/// A version small enough for the regular workers of the pool.
const SIZE: i64 = 7;
/// The two report objects the Veeam SOS-API keeps in a bucket; they are never replicated.
const VEEAM_REPORTS: [&str; 2] = [".system-d26a9498-cb7c-4a87-a44a-8ae204f5ba6c/system.xml", ".system-d26a9498-cb7c-4a87-a44a-8ae204f5ba6c/capacity.xml"];

/// The instant a version of these tests was written.
fn stamp() -> Timestamp {
    Timestamp::from_unix(BEFORE, 0).expect("a date inside the range of a timestamp")
}

/// The instant after which the resync of these tests leaves a version alone.
fn after() -> Timestamp {
    Timestamp::from_unix(BEFORE + 86_400, 0).expect("a date inside the range of a timestamp")
}

/// The resync file of a bucket: the only object the status of a resync is written to.
fn resync_file(bucket: &str) -> String {
    pathx::join(&[BUCKET_META_PREFIX, bucket, REPLICATION_DIR, RESYNC_FILE_NAME])
}

/// The replication rule of these tests: one rule for `ARN` selecting every object of `BUCKET`, with
/// the delete marker and the versioned delete switch of the s3.lite rule.
fn rule(markers: &str, deletes: &str) -> replication::Config {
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
fn disabled_rule() -> replication::Config {
    replication::Config {
        rules: vec![replication::Rule { id: "reports".into(), status: replication::DISABLED.into(), priority: 1, destination: replication::Destination { bucket: "replica-bucket".into(), arn: ARN.into(), ..Default::default() }, ..Default::default() }],
        ..Default::default()
    }
}

/// The version a heal is asked about: `status` is what the version reports for itself, `internal`
/// the per target trace of the same.
fn version(status: &str, internal: &str) -> ObjectInfo {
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
fn held(markers: &str, deletes: &str) -> ReplicationConfig {
    ReplicationConfig { config: Some(rule(markers, deletes)), remotes: Some(admin_types::BucketTargets { targets: vec![admin_types::BucketTarget { arn: ARN.into(), ..Default::default() }], ..Default::default() }) }
}

/// The same configuration while the target resyncs everything written before `before`.
fn resynced(markers: &str, deletes: &str, before: Timestamp) -> ReplicationConfig {
    ReplicationConfig { config: Some(rule(markers, deletes)), remotes: Some(admin_types::BucketTargets { targets: vec![admin_types::BucketTarget { arn: ARN.into(), reset_id: RESET.into(), reset_before_date: before, ..Default::default() }], ..Default::default() }) }
}

/// The process of a heal test: the configuration and the one reachable target of `BUCKET`, and a
/// pool whose only worker queue belongs to the test.
struct Heal {
    app: &'static AppState,
    objects: Arc<SourceObjects>,
    pool: Arc<ReplicationPool>,
    registry: Arc<BucketTargetSys>,
    stats: Arc<ReplicationStats>,
    worker: SharedQueue<Box<dyn ReplicationWorkerOperation>>,
}

fn heal_with(configs: BucketConfigs) -> Heal {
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

fn heal(config: replication::Config) -> Heal {
    heal_with(BucketConfigs::with_replication(BUCKET, config))
}

impl Heal {
    /// The replication of one version a worker took, when the heal queued one.
    async fn taken_object(&self) -> Option<ReplicateObjectInfo> {
        let taken = self.worker.receiver.lock().await.try_recv().ok()?;
        taken.as_any().downcast_ref::<ReplicateObjectInfo>().cloned()
    }

    /// The replicated delete a worker took, when the heal queued one.
    async fn taken_delete(&self) -> Option<DeletedObjectReplicationInfo> {
        let taken = self.worker.receiver.lock().await.try_recv().ok()?;
        taken.as_any().downcast_ref::<DeletedObjectReplicationInfo>().cloned()
    }

    /// Nothing at all reached the queues of the pool.
    async fn nothing_is_queued(&self) {
        assert!(self.worker.receiver.lock().await.try_recv().is_err(), "no task reached a worker of the pool");
        assert!(self.pool.mrf_replica.receiver.lock().await.try_recv().is_err(), "and nothing fell back to the backlog of the failed objects");
    }

    /// The node starts reporting the replication counters of its pool, as the replication background does.
    fn publish_stats(&self) {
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

#[tokio::test]
async fn a_version_of_a_bucket_whose_rule_is_switched_off_gets_no_decision_and_no_task() {
    let node = heal(disabled_rule());
    let info = enqueue_replication_heal_in(node.app, &Ctx::background(), version("FAILED", &format!("{ARN}=FAILED;")), held(replication::ENABLED, ""), 0).await;
    assert_eq!(info.name, OBJECT, "the version is still described");
    assert!(!info.dsc.replicate_any(), "a switched off rule selects no target for it");
    node.nothing_is_queued().await;
}

#[tokio::test]
async fn a_version_that_came_from_the_target_is_not_replicated_back_to_it() {
    let node = heal(rule(replication::ENABLED, ""));
    let replica = ObjectInfo { user_defined: HashMap::from([(xhttp::AMZ_BUCKET_REPLICATION_STATUS.into(), "REPLICA".into())]), ..version("REPLICA", &format!("{ARN}=REPLICA;")) };
    let info = enqueue_replication_heal_in(node.app, &Ctx::background(), replica, held(replication::ENABLED, ""), 0).await;
    assert!(!info.dsc.replicate_any(), "a replica is not healed back to the target it arrived from");
    node.nothing_is_queued().await;
}

#[tokio::test]
async fn a_heal_without_the_targets_of_the_bucket_is_not_started_at_all() {
    let node = heal(rule(replication::ENABLED, ""));
    let info = enqueue_replication_heal_in(node.app, &Ctx::background(), version("FAILED", &format!("{ARN}=FAILED;")), ReplicationConfig { config: Some(rule(replication::ENABLED, "")), remotes: None }, 0).await;
    assert!(info.name.is_empty() && info.bucket.is_empty(), "no version was made into a replication info");
    node.nothing_is_queued().await;
}

/// The rule of a bucket is configured while the remote targets of the bucket cannot be listed: the
/// heal still describes the version, but it has no target to resync and asks for nothing.
#[tokio::test]
async fn a_version_of_a_bucket_whose_remote_targets_are_unknown_resyncs_no_target() {
    let node = heal(rule(replication::ENABLED, ""));
    let without_targets = ReplicationConfig { config: Some(rule(replication::ENABLED, "")), remotes: None };
    let info = get_heal_replicate_object_info(node.app, version("FAILED", &format!("{ARN}=FAILED;")), &without_targets).await;
    assert_eq!(info.name, OBJECT, "the version of the bucket is still described by the heal");
    let targets = info.existing_obj_resync.targets.as_ref().expect("the resync decision was made for the version, it simply holds no target");
    assert!(targets.is_empty(), "a bucket whose targets cannot be listed resyncs nothing, it does not invent one: {targets:?}");
    assert!(!info.existing_obj_resync.must_resync_target(ARN), "the target of the rule is not among them");
    node.nothing_is_queued().await;
}

#[tokio::test]
async fn the_report_objects_of_the_veeam_sos_api_are_never_healed() {
    let node = heal(rule(replication::ENABLED, ""));
    for name in VEEAM_REPORTS {
        let info = enqueue_replication_heal_in(node.app, &Ctx::background(), ObjectInfo { name: name.into(), ..version("FAILED", &format!("{ARN}=FAILED;")) }, held(replication::ENABLED, ""), 0).await;
        assert!(info.name.is_empty(), "{name} is the bookkeeping of the backup application, not an object to copy");
    }
    node.nothing_is_queued().await;
}

/// The second remote of a bucket with two targets; it is never reachable in these tests.
const OTHER: &str = "arn:minio:replication::east:replica-bucket";

/// A version of `BUCKET` that is a delete marker.
fn marker(status: &str, internal: &str) -> ObjectInfo {
    ObjectInfo { delete_marker: true, ..version(status, internal) }
}

/// The replicated delete the wrapper of a resync is asked to queue.
fn delete_task() -> DeletedObjectReplicationInfo {
    DeletedObjectReplicationInfo {
        deleted_object: DeletedObject { object_name: OBJECT.into(), delete_marker_version_id: VERSION.into(), delete_marker: true, delete_marker_m_time: DeleteMarkerMTime { time: Some(stamp()) }, ..Default::default() },
        bucket: BUCKET.into(),
        op_type: replication::HEAL_REPLICATION_TYPE,
        event_type: REPLICATE_HEAL_DELETE.into(),
        ..Default::default()
    }
}

#[tokio::test]
async fn a_heal_of_a_bucket_without_a_replication_rule_is_not_started_at_all() {
    let node = heal(rule(replication::ENABLED, ""));
    let info = enqueue_replication_heal_in(node.app, &Ctx::background(), marker("FAILED", &format!("{ARN}=FAILED;")), ReplicationConfig { config: None, remotes: Some(admin_types::BucketTargets { targets: vec![admin_types::BucketTarget { arn: ARN.into(), ..Default::default() }], ..Default::default() }) }, 0).await;
    assert!(info.name.is_empty() && info.bucket.is_empty(), "without a rule there is no version to describe");
    node.nothing_is_queued().await;
}

#[tokio::test]
async fn a_failed_delete_marker_is_healed_as_a_replicated_delete() {
    let node = heal(rule(replication::ENABLED, ""));
    let info = enqueue_replication_heal_in(node.app, &Ctx::background(), marker("FAILED", &format!("{ARN}=FAILED;")), held(replication::ENABLED, ""), 3).await;
    assert_eq!(info.op_type, replication::HEAL_REPLICATION_TYPE, "the heal of a delete is still a heal");
    let task = node.taken_delete().await.expect("the failed delete marker is queued again");
    assert_eq!((task.bucket.as_str(), task.deleted_object.object_name.as_str()), (BUCKET, OBJECT));
    assert_eq!(task.deleted_object.delete_marker_version_id, VERSION, "the marker the delete wrote is the version the target must remove");
    assert!(task.deleted_object.version_id.is_empty(), "a delete marker purges no version of the object");
    assert!(task.deleted_object.delete_marker, "the task says it removes a delete marker");
    assert_eq!(task.deleted_object.delete_marker_m_time.time, Some(stamp()), "the target is told when the marker was written");
    assert_eq!((task.event_type.as_str(), task.op_type), (REPLICATE_HEAL_DELETE, replication::HEAL_REPLICATION_TYPE));
    assert_eq!(task.retry_count, 3, "the task carries the attempt of the heal it belongs to");
    node.nothing_is_queued().await;
}

#[tokio::test]
async fn a_failed_purge_of_a_version_is_healed_as_a_delete_of_that_version() {
    let node = heal(rule(replication::ENABLED, replication::ENABLED));
    let purged = ObjectInfo { version_purge_status: replication::VERSION_PURGE_FAILED.clone(), version_purge_status_internal: format!("{ARN}=FAILED;"), ..version("COMPLETED", &format!("{ARN}=COMPLETED;")) };
    let info = enqueue_replication_heal_in(node.app, &Ctx::background(), purged, held(replication::ENABLED, replication::ENABLED), 0).await;
    assert_eq!(info.version_purge_status, *replication::VERSION_PURGE_FAILED, "the heal reports the purge that is still open");
    let task = node.taken_delete().await.expect("the version still present on the target is purged again");
    assert_eq!(task.deleted_object.version_id, VERSION, "a purge removes the version itself, not a marker");
    assert!(task.deleted_object.delete_marker_version_id.is_empty(), "no marker is involved in a purge");
    assert_eq!(task.event_type, REPLICATE_HEAL_DELETE);
    node.nothing_is_queued().await;
}

#[tokio::test]
async fn a_replicated_delete_marker_of_a_resynced_target_is_deleted_again_for_the_reset() {
    let node = heal(rule(replication::ENABLED, ""));
    let info = enqueue_replication_heal_in(node.app, &Ctx::background(), marker("COMPLETED", &format!("{ARN}=COMPLETED;")), resynced(replication::ENABLED, "", after()), 0).await;
    assert!(info.existing_obj_resync.must_resync_target(ARN), "the reset of the target asks for the marker as well");
    let task = node.taken_delete().await.expect("a completed marker is deleted again on a target that reset");
    assert_eq!((task.target_arn.as_str(), task.reset_id.as_str()), (ARN, RESET), "the delete is addressed to the target that asked for the reset");
    assert_eq!(task.event_type, REPLICATE_HEAL_DELETE);
    node.nothing_is_queued().await;
}

#[tokio::test]
async fn a_delete_marker_with_no_trace_on_a_target_is_deleted_on_it() {
    let node = heal(rule(replication::ENABLED, ""));
    let info = enqueue_replication_heal_in(node.app, &Ctx::background(), marker("", ""), held(replication::ENABLED, ""), 0).await;
    assert!(info.existing_obj_resync.must_resync_target(ARN), "a target that never heard of the marker must get it");
    let task = node.taken_delete().await.expect("an unreplicated marker is deleted on the target");
    assert_eq!(task.deleted_object.delete_marker_version_id, VERSION);
    assert!(task.reset_id.is_empty(), "no reset is running; the target simply has no trace of the marker");
    node.nothing_is_queued().await;
}

#[tokio::test]
async fn a_delete_marker_that_came_from_the_target_is_not_deleted_back_to_it() {
    let node = heal(rule(replication::ENABLED, ""));
    let info = enqueue_replication_heal_in(node.app, &Ctx::background(), marker("REPLICA", &format!("{ARN}=REPLICA;")), held(replication::ENABLED, ""), 0).await;
    assert_eq!(info.replication_status, *replication::REPLICA, "the marker is reported as it is");
    assert!(!info.existing_obj_resync.must_resync(), "the target has its own trace of the marker and asks for nothing");
    node.nothing_is_queued().await;
}

#[tokio::test]
async fn a_delete_marker_still_waiting_for_the_target_is_sent_to_it_again() {
    let node = heal(rule(replication::ENABLED, ""));
    let info = enqueue_replication_heal_in(node.app, &Ctx::background(), marker("PENDING", &format!("{ARN}=PENDING;")), held(replication::ENABLED, ""), 1).await;
    assert_eq!(info.replication_status, *replication::PENDING, "the heal reports the marker exactly as the source holds it");
    let task = node.taken_delete().await.expect("a marker the target has not taken yet is offered to it again");
    assert_eq!((task.event_type.as_str(), task.retry_count), (REPLICATE_HEAL_DELETE, 1), "the retry of the heal is carried by the delete");
    assert_eq!(task.deleted_object.delete_marker_version_id, VERSION, "the target is told which marker is still missing there");
    node.nothing_is_queued().await;
}

/// A marker the target itself wrote is not a delete the target is waiting for, even while the target
/// resyncs everything written before its reset date: the reset asks for versions, not for the removal
/// of a marker the target made.
#[tokio::test]
async fn a_marker_the_target_wrote_is_not_deleted_back_to_it_during_a_reset() {
    let node = heal(rule(replication::ENABLED, ""));
    let info = enqueue_replication_heal_in(node.app, &Ctx::background(), marker("REPLICA", &format!("{ARN}=REPLICA;")), resynced(replication::ENABLED, "", after()), 0).await;
    assert_eq!(info.replication_status, *replication::REPLICA, "the marker keeps the trace of the target that wrote it");
    assert!(info.existing_obj_resync.must_resync_target(ARN), "the reset of the target does ask for the versions written before its date");
    node.nothing_is_queued().await;
}

#[tokio::test]
async fn a_version_still_waiting_for_the_target_is_healed_as_itself() {
    let node = heal(rule(replication::ENABLED, ""));
    let info = enqueue_replication_heal_in(node.app, &Ctx::background(), version("PENDING", &format!("{ARN}=PENDING;")), held(replication::ENABLED, ""), 0).await;
    assert_eq!(info.replication_status, *replication::PENDING, "the version is reported as pending, as the source holds it");
    let task = node.taken_object().await.expect("a version the target has not taken yet is healed");
    assert_eq!(task.event_type, REPLICATE_HEAL, "a version that never reached the target is healed, not re-copied as an existing object");
    assert_eq!(task.op_type, replication::HEAL_REPLICATION_TYPE, "no target asked for it as an existing object");
    node.nothing_is_queued().await;
}

/// A version with no modification time is not a version a heal can decide anything about: it is left
/// alone before its metadata is even read.
#[tokio::test]
async fn a_version_without_a_modification_time_is_never_healed() {
    let node = heal(rule(replication::ENABLED, ""));
    let info = enqueue_replication_heal_in(node.app, &Ctx::background(), ObjectInfo { mod_time: Timestamp::default(), ..version("FAILED", &format!("{ARN}=FAILED;")) }, held(replication::ENABLED, ""), 0).await;
    assert!(info.name.is_empty() && info.bucket.is_empty(), "an undated version is never made into a replication info");
    node.nothing_is_queued().await;
}

#[tokio::test]
async fn the_wrapper_of_a_resync_queues_nothing_without_a_resync_decision() {
    let node = heal(rule(replication::ENABLED, ""));
    queue_replicate_deletes_wrapper(&node.app.repl, delete_task(), ResyncDecision::default());
    node.nothing_is_queued().await;
}

#[tokio::test]
async fn the_wrapper_of_a_resync_queues_a_delete_only_for_the_targets_that_ask_for_it() {
    let node = heal(rule(replication::ENABLED, ""));
    let targets = HashMap::from([(ARN.to_string(), ResyncTargetDecision { replicate: true, reset_id: RESET.into(), ..Default::default() }), (OTHER.to_string(), ResyncTargetDecision { replicate: false, reset_id: RESET.into(), ..Default::default() })]);
    queue_replicate_deletes_wrapper(&node.app.repl, delete_task(), ResyncDecision { targets: Some(targets) });
    let task = node.taken_delete().await.expect("the target that asks for the resync gets the delete");
    assert_eq!((task.target_arn.as_str(), task.reset_id.as_str()), (ARN, RESET), "and only that target");
    node.nothing_is_queued().await;
}

#[tokio::test]
async fn the_wrapper_of_a_resync_queues_nothing_on_a_node_without_a_pool() {
    let (app, _notices) = app_with_events();
    let targets = HashMap::from([(ARN.to_string(), ResyncTargetDecision { replicate: true, reset_id: RESET.into(), ..Default::default() })]);
    queue_replicate_deletes_wrapper(&app.repl, delete_task(), ResyncDecision { targets: Some(targets) });
    assert!(app.repl.pool_now().is_none(), "this node never started the replication background, so the delete is dropped");
}

#[tokio::test]
async fn a_replicated_delete_is_queued_and_counted_for_every_target_it_was_tracked_for() {
    let node = heal(rule(replication::ENABLED, ""));
    node.publish_stats();
    let mut task = delete_task();
    task.deleted_object.replication_state.targets = HashMap::from([(ARN.to_string(), replication::StatusType("COMPLETED".into())), (OTHER.to_string(), replication::StatusType("FAILED".into()))]);
    schedule_replication_delete(&node.app.repl, &Ctx::background(), task, node.objects.clone() as Arc<dyn ObjectLayer>);
    let taken = node.taken_delete().await.expect("the delete reaches a worker of the pool");
    assert_eq!((taken.bucket.as_str(), taken.deleted_object.object_name.as_str()), (BUCKET, OBJECT));
    assert_eq!(taken.deleted_object.replication_state.targets.len(), 2, "the task keeps the per target trace of the delete");
    let mut counted = false;
    for _ in 0..50 {
        if node.stats.get_value(BUCKET).stats.len() == 2 {
            counted = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(counted, "the node counts the pending delete of each target the delete was tracked for");
}

#[tokio::test]
async fn a_replicated_delete_on_a_node_without_a_pool_or_counters_is_dropped_quietly() {
    let (app, _notices) = app_with_events();
    let objects = Arc::new(SourceObjects::default());
    schedule_replication_delete(&app.repl, &Ctx::background(), delete_task(), objects as Arc<dyn ObjectLayer>);
    assert!(app.repl.pool_now().is_none() && app.repl.stats_now().is_none(), "nothing was installed on this node, and the delete asks for nothing");
}

#[tokio::test]
async fn the_expiry_of_a_version_asks_the_replication_under_the_lock_whether_the_delete_replicates() {
    let node = heal(rule(replication::ENABLED, replication::ENABLED));
    let mut options = ObjectOptions { versioned: true, version_id: VERSION.into(), ..Default::default() };
    with_ilm_expiry_replication_in(node.app, &Ctx::background(), &mut options, BUCKET, OBJECT);
    let eval = options.eval_metadata_fn.clone().expect("the expiry hands its decision to the object layer under the lock");
    let (_, decision, error) = eval(version("PENDING", ""), None).await;
    assert!(error.is_none(), "the expiry of a version the layer found reports no lookup failure");
    assert!(decision.targets_map.contains_key(ARN), "a version whose purge is pending is purged on the target too");
    let mut unversioned = ObjectOptions { version_id: VERSION.into(), ..Default::default() };
    with_ilm_expiry_replication_in(node.app, &Ctx::background(), &mut unversioned, BUCKET, OBJECT);
    let eval = unversioned.eval_metadata_fn.clone().expect("the same hook for a prefix outside versioning");
    let (_, decision, _) = eval(version("PENDING", ""), None).await;
    assert!(!decision.targets_map.contains_key(ARN), "a prefix excluded from versioning has no replicated delete");
}

#[tokio::test]
async fn the_expiry_of_a_marker_pending_replication_queues_its_replicated_delete() {
    let node = heal(rule(replication::ENABLED, ""));
    schedule_ilm_expiry_replication_task(node.app, &Ctx::background(), node.objects.clone() as Arc<dyn ObjectLayer>, &marker("PENDING", &format!("{ARN}=PENDING;")), &marker("PENDING", &format!("{ARN}=PENDING;")));
    let task = node.taken_delete().await.expect("the expiry of a marker that is not replicated yet is replicated");
    assert_eq!(task.event_type, REPLICATE_ILM_DELETE, "the task says the delete came from the expiry of a lifecycle rule");
    assert_eq!(task.deleted_object.delete_marker_version_id, VERSION);
    node.nothing_is_queued().await;
}

#[tokio::test]
async fn the_expiry_of_a_version_that_is_replicated_queues_no_delete() {
    let node = heal(rule(replication::ENABLED, ""));
    schedule_ilm_expiry_replication_task(node.app, &Ctx::background(), node.objects.clone() as Arc<dyn ObjectLayer>, &marker("COMPLETED", &format!("{ARN}=COMPLETED;")), &marker("COMPLETED", &format!("{ARN}=COMPLETED;")));
    node.nothing_is_queued().await;
}
/// The same rule of `BUCKET` with the replication of existing objects switched off: it still selects the
/// version for a new write, but it refuses a version that was written before the rule existed.
fn existing_off() -> replication::Config {
    replication::Config {
        rules: vec![replication::Rule {
            id: "reports".into(),
            status: replication::ENABLED.into(),
            priority: 1,
            delete_marker_replication: replication::DeleteMarkerReplication { status: replication::ENABLED.into() },
            delete_replication: replication::DeleteReplication { status: replication::ENABLED.into() },
            existing_object_replication: replication::ExistingObjectReplication { status: replication::DISABLED.into() },
            destination: replication::Destination { bucket: "replica-bucket".into(), arn: ARN.into(), ..Default::default() },
            ..Default::default()
        }],
        ..Default::default()
    }
}

#[tokio::test]
async fn a_version_written_before_a_rule_that_refuses_existing_objects_is_reported_but_never_queued() {
    let node = heal_with(BucketConfigs::with_replication(BUCKET, existing_off()));
    let rcfg = ReplicationConfig { config: Some(existing_off()), remotes: Some(admin_types::BucketTargets { targets: vec![admin_types::BucketTarget { arn: ARN.into(), ..Default::default() }], ..Default::default() }) };
    let info = enqueue_replication_heal_in(node.app, &Ctx::background(), version("", ""), rcfg, 0).await;
    assert!(info.dsc.replicate_any(), "the rule of the bucket does select this version for a write");
    assert!(!info.existing_obj_resync.must_resync(), "and refuses it as an existing object, because the rule says so");
    assert!(info.event_type.is_empty(), "so the heal has no event to report for it");
    node.nothing_is_queued().await;
}