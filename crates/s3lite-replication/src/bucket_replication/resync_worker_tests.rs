//! The worker of a resync: what a version it was handed becomes at the replica, and what it reports
//! back for the target the resync runs for.
use crate::bucket_replication::bucket_config_doubles_tests::{BucketConfigs, with_bucket_configs};
use crate::bucket_replication::object_doubles_tests::{SourceObjects, with_replication_state};
use crate::bucket_replication::pool_sizing::PoolSizing;
use crate::bucket_replication::replication_pool::ReplicationPool;
use crate::bucket_replication::resync_worker::ResyncWorker;
use crate::bucket_replication::target_resync::newresyncer;
use crate::bucket_replication::target_workflow_tests::{ARN, OBJECT, VERSION, Notices, Wire, app_with_events, planned, reply};
use crate::internal::bucket::replication;
use crate::internal::event;
use crate::*;
use http::{Method, Response, StatusCode};
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::roundtrip::ReqBody;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::Arc;

/// The bucket whose target is resynced.
const BUCKET: &str = "source-bucket";
/// The reset the replica of these tests is resynced under.
const RESET: &str = "reset-1";
/// The instant the versions of these tests were written.
const BEFORE: i64 = 1_700_000_000;

/// The instant a version of these tests was written.
fn stamp() -> Timestamp {
    Timestamp::from_unix(BEFORE, 0).expect("a date inside the range of a timestamp")
}

/// The rule of `BUCKET`: one enabled rule that replicates deletes to `ARN`.
fn rule() -> replication::Config {
    replication::Config {
        rules: vec![replication::Rule { id: "reports".into(), status: replication::ENABLED.into(), priority: 1, delete_marker_replication: replication::DeleteMarkerReplication { status: replication::ENABLED.into() }, delete_replication: replication::DeleteReplication { status: replication::ENABLED.into() }, destination: replication::Destination { bucket: "replica-bucket".into(), arn: ARN.into(), ..Default::default() }, ..Default::default() }],
        ..Default::default()
    }
}

/// The decision the delete of the version carries: `arn` replicates it.
fn decision(arn: &str) -> String {
    format!("{arn}=true;false;{arn};reports,")
}

/// The request to resync `ARN` of `BUCKET` under `RESET`.
fn opts() -> ResyncOpts {
    ResyncOpts { bucket: BUCKET.into(), arn: ARN.into(), resync_id: RESET.into(), resync_before: stamp() }
}

/// The delete marker of the bucket that the resync walks over: the source holds it, the replica does not.
fn marker() -> ReplicateObjectInfo {
    ReplicateObjectInfo {
        bucket: BUCKET.into(),
        name: OBJECT.into(),
        version_id: VERSION.into(),
        size: 5,
        mod_time: stamp(),
        delete_marker: true,
        replication_state: ReplicationState { replicate_decision_str: decision(ARN), ..Default::default() },
        ..Default::default()
    }
}

/// The purged version of the bucket that the resync walks over: the source dropped it, the replica must too.
fn purged_version() -> ReplicateObjectInfo {
    ReplicateObjectInfo {
        bucket: BUCKET.into(),
        name: OBJECT.into(),
        version_id: VERSION.into(),
        size: 5,
        mod_time: stamp(),
        version_purge_status: replication::VERSION_PURGE_PENDING.clone(),
        replication_state: ReplicationState {
            replicate_decision_str: decision(ARN),
            targets: HashMap::from([(ARN.into(), replication::COMPLETED.clone())]),
            purge_targets: HashMap::from([(ARN.into(), replication::VERSION_PURGE_PENDING.clone())]),
            ..Default::default()
        },
        ..Default::default()
    }
}

/// A node that resyncs `BUCKET`: its replication configuration, the one reachable replica, and the
/// resync slot whose worker the tests hand versions to.
struct Node {
    app: &'static AppState,
    objects: Arc<SourceObjects>,
    resyncer: Arc<ReplicationResyncer>,
    wire: Arc<Wire>,
    notices: Arc<Notices>,
}

fn node(replies: Vec<anyhow::Result<Response<ReqBody>>>) -> Node {
    let (app, notices) = app_with_events();
    with_bucket_configs(app, BucketConfigs::with_replication(BUCKET, rule()));
    let objects = Arc::new(SourceObjects::default());
    app.infra.objects.svc_set(Some(objects.clone() as Arc<dyn ObjectLayer>));
    let registry = with_replication_state(app);
    let (mut replica, wire) = planned(replies);
    replica.reset_id = RESET.into();
    registry.arn_remotes_map.lock().insert(ARN.to_string(), ArnTarget { client: Some(Arc::new(replica)), ..Default::default() });
    let sizing = PoolSizing { workers: 0, failed_workers: 0, max_workers: 4, max_l_workers: 1, priority: "auto".into() };
    let stats_ctx = Ctx::background().child();
    stats_ctx.cancel();
    let stats = new_replication_stats(app, &stats_ctx, objects.clone() as Arc<dyn ObjectLayer>);
    app.repl.replication_stats.svc_set(Some(stats.clone() as Arc<dyn ReplicationStatsHandle>));
    let pool = Arc::new_cyclic(|me| ReplicationPool::new(Ctx::background(), objects.clone() as Arc<dyn ObjectLayer>, &sizing, stats, app, me.clone()));
    app.repl.replication_pool.set(Some(pool.clone() as Arc<dyn ReplicationPoolHandle>));
    Node { app, objects, resyncer: Arc::new(newresyncer(app)), wire, notices }
}

impl Node {
    /// The source still holds the delete marker of these tests.
    fn holds_marker(&self) {
        self.objects.store(ObjectInfo { bucket: BUCKET.into(), name: OBJECT.into(), version_id: VERSION.into(), delete_marker: true, ..Default::default() }, b"");
    }

    /// The events the replication sent for `BUCKET`.
    fn events(&self) -> Vec<event::Name> {
        self.notices.0.lock().unwrap().iter().map(|args| args.event_name).collect()
    }

    /// The worker of the resync of `ARN`, handed the versions of `handed` and reporting to `results`.
    fn worker(&self, results: tokio::sync::mpsc::Sender<TargetReplicationResyncStatus>, ctx: &Ctx) -> ResyncWorker {
        let client = self.app.repl.targets().get_remote_target_client(BUCKET, ARN).expect("the replica of the bucket is registered on this node");
        ResyncWorker { resyncer: self.resyncer.clone(), ctx: ctx.clone(), client, options: opts(), object_api: self.objects.clone() as Arc<dyn ObjectLayer>, results_ch: results }
    }
}

/// The inbox of a worker, holding `versions`.
fn inbox_of(versions: Vec<ReplicateObjectInfo>) -> tokio::sync::mpsc::Receiver<ReplicateObjectInfo> {
    let (sender, inbox) = tokio::sync::mpsc::channel(10);
    for version in versions {
        sender.try_send(version).expect("the inbox of these tests has room for its versions");
    }
    drop(sender);
    inbox
}

#[tokio::test]
async fn the_resync_of_a_delete_marker_the_replica_does_not_hold_creates_it_there() {
    let node = node(vec![Ok(reply(StatusCode::NOT_FOUND, &[("x-s3lite-error-code", "NoSuchVersion")], "")), Ok(reply(StatusCode::NO_CONTENT, &[], ""))]);
    node.holds_marker();
    let (results, mut received) = tokio::sync::mpsc::channel(4);

    node.worker(results, &Ctx::background()).run(inbox_of(vec![marker()])).await;

    let state = received.recv().await.expect("the run of the resync received the outcome of its worker");
    assert_eq!((state.object.as_str(), state.bucket.as_str()), (OBJECT, BUCKET), "the outcome names the version the worker was handed");
    assert_eq!((state.replicated_count, state.failed_count), (1, 0), "the replica holds the marker now, so the version counts as resynced");
    let requests = node.wire.take_requests();
    assert_eq!(requests.len(), 2, "the replica is asked about the marker before it is created there");
    assert_eq!(requests[1].method(), Method::DELETE);
    assert_eq!(requests[1].uri().query().unwrap(), format!("versionId={VERSION}"), "the marker created at the replica is the version of the source");
    assert_eq!(requests[1].headers()["x-s3lite-source-deletemarker"], "true", "and it is created as a delete marker");
    assert_eq!(requests[1].headers()["x-s3lite-source-mtime"], "2023-11-14T22:13:20Z", "at the instant the source wrote it");
    assert_eq!(node.events(), [event::OBJECT_REPLICATION_COMPLETE], "the bucket is told the delete is replicated");
}

#[tokio::test]
async fn the_resync_of_a_purged_version_sends_only_the_purge_to_the_replica() {
    let node = node(vec![Ok(reply(StatusCode::NO_CONTENT, &[], ""))]);
    let (results, mut received) = tokio::sync::mpsc::channel(4);

    node.worker(results, &Ctx::background()).run(inbox_of(vec![purged_version()])).await;

    let state = received.recv().await.expect("the run of the resync received the outcome of its worker");
    assert_eq!((state.replicated_count, state.failed_count), (1, 0), "a purge the replica accepted is resynced, and its version is not asked about again");
    let requests = node.wire.take_requests();
    assert_eq!(requests.len(), 1, "a purged version is not probed at the replica, it is only purged there");
    assert_eq!(requests[0].method(), Method::DELETE);
    assert_eq!(requests[0].uri().query().unwrap(), format!("versionId={VERSION}"), "the version the source purged is purged at the replica");
    assert!(!requests[0].headers().contains_key("x-s3lite-source-deletemarker"), "a purge does not create a marker at the replica");
}

#[tokio::test]
async fn a_resync_worker_whose_run_was_canceled_leaves_the_version_it_took_alone() {
    let node = node(Vec::new());
    node.holds_marker();
    let (results, mut received) = tokio::sync::mpsc::channel(4);
    let ctx = Ctx::background();
    ctx.cancel();

    node.worker(results, &ctx).run(inbox_of(vec![marker()])).await;

    assert!(node.wire.take_requests().is_empty(), "a worker of a resync that is gone sends nothing to the replica");
    assert!(received.try_recv().is_err(), "and it reports no outcome for the version it dropped");
    assert!(node.events().is_empty(), "the bucket hears nothing about a resync that was canceled");
}

#[tokio::test]
async fn a_resync_worker_stops_when_the_run_no_longer_listens_for_its_result() {
    let node = node(vec![Ok(reply(StatusCode::NOT_FOUND, &[("x-s3lite-error-code", "NoSuchVersion")], "")), Ok(reply(StatusCode::NO_CONTENT, &[], ""))]);
    node.holds_marker();
    let (results, received) = tokio::sync::mpsc::channel(1);
    drop(received);

    node.worker(results, &Ctx::background()).run(inbox_of(vec![marker(), marker()])).await;

    assert_eq!(node.wire.take_requests().len(), 2, "the worker finishes the version it took and then stops: the next one is never sent");
}
