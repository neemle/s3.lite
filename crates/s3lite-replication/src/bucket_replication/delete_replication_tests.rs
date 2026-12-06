//! The replication of one delete to the targets of its bucket: the delete that reaches the replica,
//! the marker the source no longer holds, and the replica that refuses.
use super::*;
use crate::bucket_replication::bucket_config_doubles_tests::{BucketConfigs, with_bucket_configs};
use crate::bucket_replication::delete_replication::DeleteReplication;
use crate::bucket_replication::object_doubles_tests::{SourceObjects, with_replication_state};
use crate::bucket_replication::pool_sizing::PoolSizing;
use crate::bucket_replication::target_workflow_tests::{ARN, OBJECT, VERSION, Notices, Wire, app_with_events, planned, reply};
use crate::internal::bucket::replication;
use crate::internal::event;
use crate::*;
use http::{Response, StatusCode};
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::roundtrip::ReqBody;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::Arc;

/// The bucket whose delete is replicated.
const BUCKET: &str = "source-bucket";
/// A second target of the same bucket, which this node has no client for.
const OTHER: &str = "arn:s3lite:replication::east:replica-bucket";

/// The rule of `BUCKET`: one enabled rule that replicates deletes to `ARN`.
fn rule() -> replication::Config {
    replication::Config {
        rules: vec![replication::Rule { id: "reports".into(), status: replication::ENABLED.into(), priority: 1, delete_marker_replication: replication::DeleteMarkerReplication { status: replication::ENABLED.into() }, delete_replication: replication::DeleteReplication { status: replication::ENABLED.into() }, destination: replication::Destination { bucket: "replica-bucket".into(), arn: ARN.into(), ..Default::default() }, ..Default::default() }],
        ..Default::default()
    }
}

/// The answer of a replica that holds the marker version: the probe of the delete reads it.
fn replica_head() -> Response<ReqBody> {
    reply(StatusCode::OK, &[("last-modified", "Tue, 14 Nov 2023 22:13:20 GMT"), ("etag", "\"5d41402abc4b2a76b9719d911017c592\""), ("content-type", "text/csv"), ("content-length", "5"), ("x-amz-version-id", VERSION)], "")
}

/// The decision the DELETE handler queued with the delete: rn replicates it.
fn decision(arn: &str) -> String {
    format!("{arn}=true;false;{arn};reports,")
}

/// The delete marker a worker was asked to replicate, as the DELETE handler of the source queued it.
fn marker(decision_str: &str) -> DeletedObjectReplicationInfo {
    DeletedObjectReplicationInfo {
        bucket: BUCKET.into(),
        op_type: replication::OBJECT_REPLICATION_TYPE,
        deleted_object: DeletedObject {
            object_name: OBJECT.into(),
            delete_marker_version_id: VERSION.into(),
            delete_marker: true,
            delete_marker_m_time: DeleteMarkerMTime { time: Some(Timestamp::from_unix(1_700_000_000, 0).expect("a date inside the range of a timestamp")) },
            replication_state: ReplicationState { replicate_decision_str: decision_str.into(), ..Default::default() },
            ..Default::default()
        },
        ..Default::default()
    }
}

/// The purge of a version that is replicated on `ARN`: the source dropped it, the target must too.
fn purge() -> DeletedObjectReplicationInfo {
    DeletedObjectReplicationInfo {
        bucket: BUCKET.into(),
        op_type: replication::OBJECT_REPLICATION_TYPE,
        deleted_object: DeletedObject {
            object_name: OBJECT.into(),
            version_id: VERSION.into(),
            replication_state: ReplicationState {
                replicate_decision_str: decision(ARN),
                targets: HashMap::from([(ARN.into(), replication::COMPLETED.clone())]),
                purge_targets: HashMap::from([(ARN.into(), replication::VERSION_PURGE_PENDING.clone())]),
                ..Default::default()
            },
            ..Default::default()
        },
        ..Default::default()
    }
}

/// A node that replicates deletes: the configuration of `BUCKET`, the one reachable replica, and a
/// pool that is only there so a failed delete can be queued for another round.
struct Node {
    app: &'static AppState,
    objects: Arc<SourceObjects>,
    pool: Arc<ReplicationPool>,
    wire: Arc<Wire>,
    notices: Arc<Notices>,
}

fn node_with(replies: Vec<anyhow::Result<Response<ReqBody>>>, configs: BucketConfigs) -> Node {
    let (app, notices) = app_with_events();
    with_bucket_configs(app, configs);
    let objects = Arc::new(SourceObjects::default());
    app.infra.objects.svc_set(Some(objects.clone() as Arc<dyn ObjectLayer>));
    let registry = with_replication_state(app);
    let (target, wire) = planned(replies);
    registry.arn_remotes_map.lock().insert(ARN.to_string(), ArnTarget { client: Some(Arc::new(target)), ..Default::default() });
    let sizing = PoolSizing { workers: 0, failed_workers: 0, max_workers: 4, max_l_workers: 1, priority: "auto".into() };
    let stats_ctx = Ctx::background().child();
    stats_ctx.cancel();
    let stats = new_replication_stats(app, &stats_ctx, objects.clone() as Arc<dyn ObjectLayer>);
    app.repl.replication_stats.svc_set(Some(stats.clone() as Arc<dyn ReplicationStatsHandle>));
    let pool = Arc::new_cyclic(|me| ReplicationPool::new(Ctx::background(), objects.clone() as Arc<dyn ObjectLayer>, &sizing, stats, app, me.clone()));
    app.repl.replication_pool.set(Some(pool.clone() as Arc<dyn ReplicationPoolHandle>));
    Node { app, objects, pool, wire, notices }
}

fn node(configs: BucketConfigs) -> Node {
    node_with(Vec::new(), configs)
}

/// The node of a bucket that is replicated to `ARN`.
fn replicated_node(replies: Vec<anyhow::Result<Response<ReqBody>>>) -> Node {
    node_with(replies, BucketConfigs::with_replication(BUCKET, rule()))
}

impl Node {
    /// The events the replication sent for `BUCKET`.
    fn events(&self) -> Vec<event::Name> {
        self.notices.0.lock().unwrap().iter().map(|args| args.event_name).collect()
    }

    /// The failed deletes this node queued for another round.
    async fn queued_again(&self) -> Option<MRFReplicateEntry> {
        self.pool.mrf_save.receiver.lock().await.try_recv().ok()
    }
}

#[tokio::test]
async fn a_delete_of_a_bucket_without_a_replication_config_is_reported_as_not_tracked() {
    let node = node(BucketConfigs::default());
    let infos = DeleteReplication::new(node.app, &Ctx::background(), marker(&decision(ARN)), node.objects.clone() as Arc<dyn ObjectLayer>).run().await;
    assert!(infos.targets.is_empty(), "a bucket that lost its config has no target to delete at");
    assert!(node.wire.take_requests().is_empty(), "nothing was sent to the replica");
    assert_eq!(node.events(), [event::OBJECT_REPLICATION_NOT_TRACKED], "the owner is told the delete is not tracked");
}

#[tokio::test]
async fn a_delete_of_a_bucket_whose_config_cannot_be_read_is_reported_as_not_tracked() {
    let node = node(BucketConfigs { unreadable: vec![BUCKET.into()], ..Default::default() });
    let infos = DeleteReplication::new(node.app, &Ctx::background(), marker(&decision(ARN)), node.objects.clone() as Arc<dyn ObjectLayer>).run().await;
    assert!(infos.targets.is_empty(), "a config this node cannot read decides nothing");
    assert_eq!(node.events(), [event::OBJECT_REPLICATION_NOT_TRACKED], "and the delete is reported as untracked instead of dropped");
}

#[tokio::test]
async fn a_delete_with_a_garbled_decision_is_reported_as_not_tracked() {
    let node = replicated_node(Vec::new());
    let infos = DeleteReplication::new(node.app, &Ctx::background(), marker("not-a-decision"), node.objects.clone() as Arc<dyn ObjectLayer>).run().await;
    assert!(infos.targets.is_empty(), "a decision that cannot be read names no target");
    assert_eq!(node.events(), [event::OBJECT_REPLICATION_NOT_TRACKED], "the queued delete is reported instead of guessed");
}

#[tokio::test]
async fn a_replicated_delete_marker_is_deleted_on_the_target_and_the_source_records_the_state() {
    let node = replicated_node(vec![Ok(replica_head()), Ok(reply(StatusCode::NO_CONTENT, &[], ""))]);
    node.objects.store(ObjectInfo { bucket: BUCKET.into(), name: OBJECT.into(), version_id: VERSION.into(), delete_marker: true, ..Default::default() }, b"");

    let infos = DeleteReplication::new(node.app, &Ctx::background(), marker(&decision(ARN)), node.objects.clone() as Arc<dyn ObjectLayer>).run().await;
    assert_eq!(infos.replication_status(), *replication::COMPLETED, "the marker is deleted on the replica");
    let requests = node.wire.take_requests();
    assert_eq!(requests.len(), 2, "the replica is asked about the marker before it is deleted there");
    assert_eq!(requests[0].method(), http::Method::HEAD, "the probe comes first");
    assert_eq!(requests[1].method(), http::Method::DELETE, "then the delete of the marker version");
    assert_eq!(requests[1].uri().query().unwrap(), format!("versionId={VERSION}"), "which is the version the task names");
    assert_eq!(*node.objects.deletes.lock().unwrap(), vec![(BUCKET.to_string(), OBJECT.to_string(), VERSION.to_string())], "the source keeps its own marker deleted under the new state");
    assert_eq!(node.events(), [event::OBJECT_REPLICATION_COMPLETE], "and the bucket is told the delete is replicated");
}

#[tokio::test]
async fn the_creation_of_a_marker_the_source_no_longer_holds_is_dropped() {
    let node = replicated_node(Vec::new());
    node.objects.missing_versions.lock().unwrap().insert(OBJECT.into());

    let infos = DeleteReplication::new(node.app, &Ctx::background(), marker(&decision(ARN)), node.objects.clone() as Arc<dyn ObjectLayer>).replicate().await;
    assert!(infos.targets.is_empty(), "another frontend purged the marker: the queued creation is stale");
    assert!(node.wire.take_requests().is_empty(), "so the replica is never asked to recreate the marker");
    assert!(node.events().is_empty(), "a stale creation is not an event for the bucket");
    assert!(node.queued_again().await.is_none(), "and nothing is queued for another round");
}

#[tokio::test]
async fn the_creation_of_a_marker_the_source_cannot_read_is_queued_for_another_round() {
    let node = replicated_node(Vec::new());
    node.objects.unreadable.lock().unwrap().insert(OBJECT.into());

    let infos = DeleteReplication::new(node.app, &Ctx::background(), marker(&decision(ARN)), node.objects.clone() as Arc<dyn ObjectLayer>).replicate().await;
    assert!(infos.targets.is_empty(), "a failed read of the source is not absence, so nothing is sent");
    let entry = node.queued_again().await.expect("the delete waits for another round instead of being guessed");
    assert_eq!((entry.bucket.as_str(), entry.object.as_str(), entry.version_id.as_str()), (BUCKET, OBJECT, VERSION), "the whole delete is saved for the retry");
    assert_eq!(node.events(), [event::OBJECT_REPLICATION_NOT_TRACKED], "and the round that gave up says so");
}

#[tokio::test]
async fn the_purge_of_a_replicated_version_is_reported_with_the_purge_status() {
    let node = replicated_node(vec![Ok(reply(StatusCode::NO_CONTENT, &[], ""))]);
    let mut task = DeleteReplication::new(node.app, &Ctx::background(), purge(), node.objects.clone() as Arc<dyn ObjectLayer>);
    let infos = task.replicate().await;

    assert_eq!(infos.targets[0].version_purge_status, *replication::VERSION_PURGE_COMPLETE, "the replica purged the version");
    assert!(infos.targets[0].replication_status.empty(), "a purge says nothing about the creation of the version");
    assert_eq!(task.status, *replication::COMPLETED, "the audit of a purge reports its own status as completed");
    assert_eq!(*node.objects.deletes.lock().unwrap(), vec![(BUCKET.to_string(), OBJECT.to_string(), VERSION.to_string())], "the source records the purge it already made");
}

#[tokio::test]
async fn a_delete_queued_for_one_target_is_not_sent_to_the_other_targets() {
    let node = replicated_node(Vec::new());
    node.objects.store(ObjectInfo { bucket: BUCKET.into(), name: OBJECT.into(), version_id: VERSION.into(), delete_marker: true, ..Default::default() }, b"");
    let mut queued = marker(&decision(ARN));
    queued.target_arn = OTHER.into();

    let mut task = DeleteReplication::new(node.app, &Ctx::background(), queued, node.objects.clone() as Arc<dyn ObjectLayer>);
    let infos = task.replicate().await;
    assert!(infos.targets.is_empty(), "the delete was queued for another target than this one");
    assert!(node.wire.take_requests().is_empty(), "so this target is not asked for it");
    assert!(task.status.empty(), "and no status is claimed for a delete that was not tried");
}

#[tokio::test]
async fn a_delete_for_a_target_this_node_has_no_client_for_is_reported_as_missing() {
    let node = replicated_node(Vec::new());
    node.objects.store(ObjectInfo { bucket: BUCKET.into(), name: OBJECT.into(), version_id: VERSION.into(), delete_marker: true, ..Default::default() }, b"");

    let infos = DeleteReplication::new(node.app, &Ctx::background(), marker(&decision(OTHER)), node.objects.clone() as Arc<dyn ObjectLayer>).replicate().await;
    assert!(infos.targets.is_empty(), "the node could not reach the target the decision names");
    assert_eq!(node.events(), [event::OBJECT_REPLICATION_NOT_TRACKED, event::OBJECT_REPLICATION_COMPLETE], "the target is reported missing, and the source delete is still reported");
}

#[tokio::test]
async fn a_delete_the_target_refuses_is_queued_for_another_round() {
    let node = replicated_node(vec![Ok(replica_head()), Ok(reply(StatusCode::FORBIDDEN, &[], "<Error><Code>AccessDenied</Code><Message>Cannot delete this version</Message></Error>"))]);
    node.objects.store(ObjectInfo { bucket: BUCKET.into(), name: OBJECT.into(), version_id: VERSION.into(), delete_marker: true, ..Default::default() }, b"");

    let mut task = DeleteReplication::new(node.app, &Ctx::background(), marker(&decision(ARN)), node.objects.clone() as Arc<dyn ObjectLayer>);
    let infos = task.replicate().await;
    assert_eq!(task.status, *replication::FAILED, "the replica refused the delete of the marker");
    assert_eq!(infos.replication_status(), *replication::FAILED, "and the target reports the same");
    let entry = node.queued_again().await.expect("a refused delete is tried again later");
    assert_eq!((entry.object.as_str(), entry.version_id.as_str(), entry.retry_count), (OBJECT, VERSION, 1), "one retry is counted");
    assert_eq!(node.events(), [event::OBJECT_REPLICATION_FAILED], "the bucket is told the delete failed");
}

#[tokio::test]
async fn a_delete_whose_name_is_locked_waits_and_is_queued_for_another_round() {
    let node = replicated_node(Vec::new());
    let ctx = Ctx::background().child();
    ctx.cancel();

    let infos = DeleteReplication::new(node.app, &ctx, marker(&decision(ARN)), node.objects.clone() as Arc<dyn ObjectLayer>).replicate().await;
    assert!(infos.targets.is_empty(), "the delete of the name is held by another operation");
    assert!(node.queued_again().await.is_some(), "so the delete waits for a later round");
    assert_eq!(node.events(), [event::OBJECT_REPLICATION_NOT_TRACKED], "and the round that gave up says so");
}

#[tokio::test]
async fn a_source_that_refuses_the_delete_still_reports_the_event_it_reached() {
    let node = replicated_node(vec![Ok(replica_head()), Ok(reply(StatusCode::NO_CONTENT, &[], ""))]);
    node.objects.store(ObjectInfo { bucket: BUCKET.into(), name: OBJECT.into(), version_id: VERSION.into(), delete_marker: true, ..Default::default() }, b"");
    node.objects.refused_deletes.lock().unwrap().insert(OBJECT.into());

    let infos = DeleteReplication::new(node.app, &Ctx::background(), marker(&decision(ARN)), node.objects.clone() as Arc<dyn ObjectLayer>).replicate().await;
    assert_eq!(infos.replication_status(), *replication::COMPLETED, "the replica did delete the marker");
    assert_eq!(node.events(), [event::OBJECT_REPLICATION_COMPLETE], "the source still reports the event it reached, without the object it could not write");
}
#[tokio::test]
async fn the_purge_of_a_version_the_replica_already_purged_is_not_sent_again() {
    let node = replicated_node(Vec::new());
    let mut queued = purge();
    queued.deleted_object.replication_state.purge_targets = HashMap::from([(ARN.into(), replication::VERSION_PURGE_COMPLETE.clone())]);

    let mut task = DeleteReplication::new(node.app, &Ctx::background(), queued, node.objects.clone() as Arc<dyn ObjectLayer>);
    let infos = task.replicate().await;

    assert!(node.wire.take_requests().is_empty(), "the replica purged the version already, so it is not asked again");
    assert_eq!(infos.targets[0].version_purge_status, *replication::VERSION_PURGE_COMPLETE, "the purge of the source is still reported complete");
    assert_eq!(task.status, *replication::COMPLETED, "and the audit reports the purge it did not have to repeat");
}

/// The decision the DELETE handler queued when its rule leaves `arn` out of replicating the delete.
fn decision_excluding(arn: &str) -> String {
    format!("{arn}=false;false;{arn};reports,")
}

#[tokio::test]
async fn a_target_the_queued_decision_leaves_out_of_the_delete_is_never_asked() {
    let node = replicated_node(Vec::new());
    node.objects.store(ObjectInfo { bucket: BUCKET.into(), name: OBJECT.into(), version_id: VERSION.into(), delete_marker: true, ..Default::default() }, b"");

    let infos = DeleteReplication::new(node.app, &Ctx::background(), marker(&decision_excluding(ARN)), node.objects.clone() as Arc<dyn ObjectLayer>).replicate().await;
    assert!(infos.targets.is_empty(), "the delete was queued with this target told not to replicate it");
    assert!(node.wire.take_requests().is_empty(), "so the replica is not even contacted");
    assert_eq!(*node.objects.deletes.lock().unwrap(), vec![(BUCKET.to_string(), OBJECT.to_string(), VERSION.to_string())], "the source still records its own delete");
    assert_eq!(node.events(), [event::OBJECT_REPLICATION_COMPLETE], "and the delete is reported, with nothing to send");
}

#[tokio::test]
async fn a_replicated_delete_whose_source_version_is_gone_still_names_the_marker_it_replicated() {
    let node = replicated_node(vec![Ok(replica_head()), Ok(reply(StatusCode::NO_CONTENT, &[], ""))]);
    node.objects.store(ObjectInfo { bucket: BUCKET.into(), name: OBJECT.into(), version_id: VERSION.into(), delete_marker: true, ..Default::default() }, b"");
    node.objects.gone_deletes.lock().unwrap().insert(OBJECT.into());

    let infos = DeleteReplication::new(node.app, &Ctx::background(), marker(&decision(ARN)), node.objects.clone() as Arc<dyn ObjectLayer>).replicate().await;
    assert_eq!(infos.replication_status(), *replication::COMPLETED, "the replica did delete the marker it held");
    let events = node.notices.0.lock().unwrap().clone();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_name, event::OBJECT_REPLICATION_COMPLETE, "the delete of the replica is still an event for the bucket");
    assert_eq!(events[0].object.name, OBJECT, "the replica took the delete, so the notification names the marker the delete carried");
    assert_eq!(events[0].object.version_id, VERSION, "and the marker version the delete names, even though this node no longer holds it");
    assert!(events[0].object.delete_marker, "the event is about the delete marker the source was to write");
}

/// The delete of an object that has no version of its own: what the DELETE handler of a bucket that is
/// not versioned queues (crates/s3lite-s3-api/src/delete.rs:229 puts the version of the object into one
/// of the two fields, so an object with no version leaves both empty).
fn unversioned_delete() -> DeletedObjectReplicationInfo {
    DeletedObjectReplicationInfo {
        bucket: BUCKET.into(),
        op_type: replication::OBJECT_REPLICATION_TYPE,
        deleted_object: DeletedObject {
            object_name: OBJECT.into(),
            replication_state: ReplicationState { replicate_decision_str: decision(ARN), ..Default::default() },
            ..Default::default()
        },
        ..Default::default()
    }
}

#[tokio::test]
async fn a_delete_that_names_no_version_is_sent_without_any_probe_of_a_marker() {
    let node = replicated_node(vec![Ok(reply(StatusCode::NO_CONTENT, &[], ""))]);
    node.objects.store(ObjectInfo { bucket: BUCKET.into(), name: OBJECT.into(), ..Default::default() }, b"");

    let infos = DeleteReplication::new(node.app, &Ctx::background(), unversioned_delete(), node.objects.clone() as Arc<dyn ObjectLayer>).replicate().await;
    assert_eq!(infos.replication_status(), *replication::COMPLETED, "the replica dropped the object the delete names");
    assert!(node.objects.lookups.lock().unwrap().is_empty(), "a delete with no marker version has no creation to re-check at the source");

    let requests = node.wire.take_requests();
    assert_eq!(requests.len(), 1, "the replica is asked once, to drop the object, and never about a marker");
    assert_eq!(requests[0].method(), http::Method::DELETE);
    assert!(!requests[0].uri().query().unwrap_or_default().contains("versionId"), "the delete names no version, so none goes into the request");
    assert_eq!(*node.objects.deletes.lock().unwrap(), vec![(BUCKET.to_string(), OBJECT.to_string(), String::new())], "the source records its own delete of the versionless object");
    assert_eq!(node.events(), [event::OBJECT_REPLICATION_COMPLETE], "and the bucket is told the delete is replicated");
}