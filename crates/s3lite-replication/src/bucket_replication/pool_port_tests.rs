//! The narrow ports of the core over the replication types: what the scheduling hooks, the resync, the
//! backlog and the workers of a pool answer to a caller that only knows the port.
use super::*;
use crate::admin_types;
use crate::bucket_replication::bucket_config_doubles_tests::{BucketConfigs, with_bucket_configs};
use crate::bucket_replication::object_doubles_tests::{SourceObjects, with_replication_state};
use crate::bucket_replication::pool_sizing::PoolSizing;
use crate::bucket_replication::resyncer_status_tests::with_resync_metrics;
use crate::bucket_replication::target_replication::capped;
use crate::bucket_replication::target_workflow_tests::{ARN, OBJECT, VERSION, app_with_events, planned};
use crate::internal::bucket::replication;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::Arc;

const BUCKET: &str = "photos";
const RESET: &str = "reset-1";

/// The instant a version of these tests was written.
fn stamp() -> Timestamp {
    Timestamp::from_unix(1_700_000_000, 0).expect("a date inside the range of a timestamp")
}

/// The rule of `BUCKET`: one enabled rule for `ARN` that selects every object and delete of the bucket.
fn rule() -> replication::Config {
    replication::Config {
        rules: vec![replication::Rule { id: "reports".into(), status: replication::ENABLED.into(), priority: 1, delete_marker_replication: replication::DeleteMarkerReplication { status: replication::ENABLED.into() }, delete_replication: replication::DeleteReplication { status: replication::ENABLED.into() }, destination: replication::Destination { bucket: "replica-bucket".into(), arn: ARN.into(), ..Default::default() }, ..Default::default() }],
        ..Default::default()
    }
}

/// The replication of `BUCKET` as the heal and the expiry of a lifecycle rule are handed it: the rule
/// of the bucket and its one remote target.
fn config() -> ReplicationConfig {
    ReplicationConfig { config: Some(rule()), remotes: Some(admin_types::BucketTargets { targets: vec![admin_types::BucketTarget { arn: ARN.into(), ..Default::default() }], ..Default::default() }) }
}

/// A version of `BUCKET` that reports `status` for itself.
fn version(status: &str) -> ObjectInfo {
    ObjectInfo { bucket: BUCKET.into(), name: OBJECT.into(), version_id: VERSION.into(), size: 7, mod_time: stamp(), replication_status: replication::StatusType(status.into()), ..Default::default() }
}

/// A node that reports its replication: a pool whose only worker queue belongs to the test.
struct Node {
    app: &'static AppState,
    objects: Arc<SourceObjects>,
    pool: Arc<ReplicationPool>,
    worker: SharedQueue<Box<dyn ReplicationWorkerOperation>>,
}

fn node() -> Node {
    let (app, _notices) = app_with_events();
    with_bucket_configs(app, BucketConfigs::with_replication(BUCKET, rule()));
    let objects = Arc::new(SourceObjects::default());
    app.infra.objects.svc_set(Some(objects.clone() as Arc<dyn ObjectLayer>));
    let registry = with_replication_state(app);
    let (silent, _wire) = planned(Vec::new());
    registry.arn_remotes_map.lock().insert(ARN.to_string(), ArnTarget { client: Some(Arc::new(silent)), ..Default::default() });
    let sizing = PoolSizing { workers: 0, failed_workers: 0, max_workers: 4, max_l_workers: 1, priority: "auto".into() };
    let stats_ctx = Ctx::background().child();
    stats_ctx.cancel();
    let stats = new_replication_stats(app, &stats_ctx, objects.clone() as Arc<dyn ObjectLayer>);
    let pool = Arc::new_cyclic(|me| ReplicationPool::new(Ctx::background(), objects.clone() as Arc<dyn ObjectLayer>, &sizing, stats, app, me.clone()));
    let worker = SharedQueue::new(4);
    pool.workers.write().push(worker.sender.clone());
    app.repl.replication_pool.set(Some(pool.clone() as Arc<dyn ReplicationPoolHandle>));
    Node { app, objects, pool, worker }
}

impl Node {
    /// The replication of one version a worker of the pool took, when the port queued one.
    async fn taken_object(&self) -> Option<ReplicateObjectInfo> {
        let taken = self.worker.receiver.lock().await.try_recv().ok()?;
        taken.as_any().downcast_ref::<ReplicateObjectInfo>().cloned()
    }

    /// The replicated delete a worker of the pool took, when the port queued one.
    async fn taken_delete(&self) -> Option<DeletedObjectReplicationInfo> {
        let taken = self.worker.receiver.lock().await.try_recv().ok()?;
        taken.as_any().downcast_ref::<DeletedObjectReplicationInfo>().cloned()
    }
}

#[tokio::test]
async fn the_scheduling_port_heals_a_failed_version_and_hands_the_expiry_of_a_delete_to_the_object_layer() {
    let node = node();
    install_replication_scheduling(node.app);
    let scheduling = node.app.repl.scheduling.clone().expect("the ILM and heal hooks of the replication are installed on the node");

    let info = scheduling.enqueue_replication_heal(&Ctx::background(), version("FAILED"), config(), 2).await;
    assert_eq!((info.event_type.as_str(), info.retry_count), (REPLICATE_HEAL, 2), "a failed version is healed as a failed replication and keeps the retry it was given");
    let taken = node.taken_object().await.expect("the heal queued the version for a worker of the pool");
    assert_eq!((taken.bucket.as_str(), taken.name.as_str(), taken.version_id.as_str()), (BUCKET, OBJECT, VERSION), "the worker is told which version to replicate");

    let mut options = ObjectOptions { versioned: true, version_id: VERSION.into(), ..Default::default() };
    scheduling.with_ilm_expiry_replication(&Ctx::background(), &mut options, BUCKET, OBJECT);
    let eval = options.eval_metadata_fn.clone().expect("the expiry asks the replication of its delete under the object lock");
    let (_, decision, error) = eval(version("PENDING"), None).await;
    assert!(error.is_none(), "the expiry of a version the layer found reports no lookup failure");
    assert!(decision.targets_map.contains_key(ARN), "a version pending replication is purged on the target too");
}

#[tokio::test]
async fn the_scheduling_port_queues_the_replicated_delete_of_an_expired_marker() {
    let node = node();
    install_replication_scheduling(node.app);
    let scheduling = node.app.repl.scheduling.clone().expect("the ILM and heal hooks of the replication are installed on the node");
    let marker = ObjectInfo { delete_marker: true, ..version("PENDING") };

    scheduling.schedule_ilm_expiry_replication(&Ctx::background(), node.objects.clone() as Arc<dyn ObjectLayer>, &marker, &marker);
    let taken = node.taken_delete().await.expect("the expiry of a marker that is not replicated yet is replicated");
    assert_eq!(taken.event_type, REPLICATE_ILM_DELETE, "the task says the delete came from the expiry of a lifecycle rule");
    assert_eq!(taken.deleted_object.delete_marker_version_id, VERSION, "and which marker expired");

    let replicated = ObjectInfo { delete_marker: true, ..version("COMPLETED") };
    scheduling.schedule_ilm_expiry_replication(&Ctx::background(), node.objects.clone() as Arc<dyn ObjectLayer>, &replicated, &replicated);
    assert!(node.taken_delete().await.is_none(), "a marker that is replicated needs no replicated delete");
}

#[tokio::test]
async fn the_resync_port_refuses_a_resync_without_a_bucket_or_without_a_target() {
    let node = node();
    let objects = node.objects.clone() as Arc<dyn ObjectLayer>;
    let no_bucket = ReplicationResync::start_resync(&*node.pool, &Ctx::background(), objects.clone(), ResyncOpts { arn: ARN.into(), resync_id: RESET.into(), ..Default::default() }).await.unwrap_err();
    assert_eq!(no_bucket.to_string(), "bucket name is empty", "a resync is always asked for one bucket");
    let no_target = ReplicationResync::start_resync(&*node.pool, &Ctx::background(), objects, ResyncOpts { bucket: BUCKET.into(), resync_id: RESET.into(), ..Default::default() }).await.unwrap_err();
    assert_eq!(no_target.to_string(), "target ARN specified for resync is empty", "and for one target of it");
}

#[tokio::test]
async fn the_resync_port_cancels_the_runs_of_a_reset_and_forgets_the_status_of_a_bucket() {
    let node = node();
    with_resync_metrics(node.app);
    let state = TargetReplicationResyncStatus { resync_id: RESET.into(), resync_before_date: stamp(), resync_status: RESYNC_PENDING, bucket: BUCKET.into(), ..Default::default() };
    let mut tracked = new_bucket_resync_status(BUCKET);
    tracked.targets_map.insert(ARN.into(), state);
    node.pool.resyncer.status_map.lock().insert(BUCKET.into(), tracked);

    ReplicationResync::cancel_resync_id(&*node.pool, RESET).await;
    let canceled = node.pool.resyncer.status_map.lock().get(BUCKET).expect("the bucket is still tracked").targets_map[ARN].clone();
    assert_eq!(canceled.resync_status, RESYNC_CANCELED, "a resync of the reset that had not finished is canceled where it stands");
    assert!(canceled.last_update > Timestamp::default(), "the cancellation stamps the target it canceled");

    ReplicationResync::delete_resync_metadata(&*node.pool, &Ctx::background(), BUCKET).await;
    assert!(!node.pool.resyncer.status_map.lock().contains_key(BUCKET), "the node forgets the resync status of the bucket it was asked to drop");

    let not_ready = ReplicationResync::init_resync(&*node.pool, &Ctx::background(), Vec::new(), None).unwrap_err();
    assert!(not_ready.is::<PeerError>(), "no resync is resumed before the object layer of the node is there: {not_ready}");
}

#[tokio::test]
async fn the_backlog_port_reports_only_the_failed_objects_this_node_saved_and_the_workers_port_resizes_the_pool() {
    let node = node();
    node.pool.queue_mrf_save(MRFReplicateEntry { bucket: BUCKET.into(), object: OBJECT.into(), version_id: VERSION.into(), retry_count: 1, sz: 7, ..Default::default() });
    let mut reported = ReplicationBacklog::get_mrf(&*node.pool, &Ctx::background(), BUCKET).await;
    assert!(reported.recv().await.is_none(), "getMRF reads the file of the node, not the backlog still waiting in memory");

    ReplicationWorkers::resize_worker_priority(&*node.pool, "fast", 2, 1);
    assert_eq!(*node.pool.priority.read(), "fast", "the pool works at the priority the node asked for");
    assert_eq!(node.pool.workers.read().len(), capped(WORKER_MAX_LIMIT, 2), "and with the workers of that priority, capped by the maximum");
    assert_eq!(ReplicationWorkers::active_workers(&*node.pool), 0, "no task is in a worker yet");
    node.pool.ctx.cancel();
}