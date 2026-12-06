use super::*;

#[test]
fn the_status_the_source_records_names_the_reset_of_each_target_that_was_resynced() {
    let resynced = ReplicatedTargetInfo { arn: "arn:target:one".to_string(), resync_timestamp: "2024-01-02T03:04:05Z;reset-1".to_string(), ..Default::default() };
    let plain = ReplicatedTargetInfo { arn: "arn:target:two".to_string(), ..Default::default() };
    let infos = ReplicatedInfos { targets: vec![resynced.clone(), plain.clone()], ..Default::default() };
    let mut object = ObjectInfo::default();
    ObjectReplication::write_status(&mut object, "COMPLETED", &infos);
    assert_eq!(object.user_defined.get(&target_reset_header(&resynced.arn)), Some(&resynced.resync_timestamp));
    assert!(!object.user_defined.contains_key(&target_reset_header(&plain.arn)), "a target that was not resynced has no reset to record");
    assert!(object.user_defined.contains_key(xhttp::AMZ_BUCKET_REPLICATION_STATUS));
}

/// One version to all the targets of its bucket: what the source records about the attempt, and
/// what it does when the config, the lock, the target or its own metadata write refuses.
use crate::bucket_replication::bucket_config_doubles_tests::{BucketConfigs, with_bucket_configs};
use crate::bucket_replication::object_doubles_tests::{SourceObjects, with_replication_state};
use crate::bucket_replication::constants::REPLICATE_NONE;
use crate::bucket_replication::pool_sizing::PoolSizing;
use crate::bucket_replication::replication_pool::ReplicationPool;
use crate::bucket_replication::target_workflow_tests::{app_with_events, planned, reply, Notices, Wire, ARN, OBJECT, VERSION};
use http::{Method, Response, StatusCode};
use s3lite_kernel::domain::kernel::roundtrip::ReqBody;
use s3lite_time::Timestamp;
use std::collections::HashMap;

/// The bucket whose version is replicated.
const BUCKET: &str = "source-bucket";
/// A second target of the same bucket, which this node has no client for.
const OTHER: &str = "arn:s3lite:replication::east:replica-bucket";
/// The body of the version stored at the source.
const BODY: &[u8] = b"hello";

/// The replication config of `BUCKET`: one enabled rule per target, in the order given.
fn config_to(arns: &[&str]) -> replication::Config {
    let mut rules = Vec::new();
    for (index, arn) in arns.iter().enumerate() {
        rules.push(replication::Rule {
            id: format!("rule-{index}"),
            status: replication::ENABLED.into(),
            priority: (index + 1) as _,
            destination: replication::Destination { bucket: "replica-bucket".into(), arn: (*arn).into(), ..Default::default() },
            ..Default::default()
        });
    }
    replication::Config { rules, ..Default::default() }
}

/// The answer of a replica that holds the version exactly as the source has it.
fn replica_head() -> Response<ReqBody> {
    reply(StatusCode::OK, &[("last-modified", "Tue, 14 Nov 2023 22:13:20 GMT"), ("etag", "\"5d41402abc4b2a76b9719d911017c592\""), ("content-type", "text/csv"), ("content-length", "5"), ("x-amz-version-id", VERSION)], "")
}

/// The answer of a replica that does not hold the version at all.
fn missing_version() -> Response<ReqBody> {
    reply(StatusCode::NOT_FOUND, &[("x-s3lite-error-code", "NoSuchVersion")], "")
}

/// The answer of a replica that accepted the uploaded version.
fn accepted() -> Response<ReqBody> {
    reply(StatusCode::OK, &[("etag", "\"5d41402abc4b2a76b9719d911017c592\"")], "")
}

/// The answer of a replica that refuses the version.
fn refused() -> Response<ReqBody> {
    reply(StatusCode::FORBIDDEN, &[], "<Error><Code>AccessDenied</Code><Message>Access Denied</Message></Error>")
}

/// A node that replicates versions: the configuration of `BUCKET`, the one reachable replica, the
/// object layer holding the version, and a pool so a failed round can be queued again.
struct Node {
    app: &'static AppState,
    objects: Arc<SourceObjects>,
    pool: Arc<ReplicationPool>,
    wire: Arc<Wire>,
    notices: Arc<Notices>,
}

/// The node of a bucket replicated to `ARN`; `reset_id` is the reset the target is resyncing under.
fn node_at(replies: Vec<anyhow::Result<Response<ReqBody>>>, configs: BucketConfigs, reset_id: &str) -> Node {
    let (app, notices) = app_with_events();
    with_bucket_configs(app, configs);
    let objects = Arc::new(SourceObjects::default());
    app.infra.objects.svc_set(Some(objects.clone() as Arc<dyn ObjectLayer>));
    let registry = with_replication_state(app);
    let (mut target, wire) = planned(replies);
    target.reset_id = reset_id.to_string();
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

fn node_with(replies: Vec<anyhow::Result<Response<ReqBody>>>) -> Node {
    node_at(replies, BucketConfigs::with_replication(BUCKET, config_to(&[ARN])), "")
}

impl Node {
    /// Stores the version at the source, with the per target status the source already recorded for it.
    fn store(&self, status_internal: &str) {
        self.objects.store(ObjectInfo {
            bucket: BUCKET.into(),
            name: OBJECT.into(),
            version_id: VERSION.into(),
            mod_time: Timestamp::from_unix(1_700_000_000, 0).expect("a date inside the range of a timestamp"),
            size: BODY.len() as i64,
            actual_size: Some(BODY.len() as i64),
            e_tag: "5d41402abc4b2a76b9719d911017c592".into(),
            content_type: "text/csv".into(),
            replication_status_internal: status_internal.into(),
            ..Default::default()
        }, BODY);
    }

    /// The task a worker was given for the stored version.
    fn task(&self) -> ReplicateObjectInfo {
        ReplicateObjectInfo {
            bucket: BUCKET.into(),
            name: OBJECT.into(),
            version_id: VERSION.into(),
            size: BODY.len() as i64,
            actual_size: BODY.len() as i64,
            mod_time: Timestamp::from_unix(1_700_000_000, 0).expect("a date inside the range of a timestamp"),
            op_type: replication::OBJECT_REPLICATION_TYPE,
            ..Default::default()
        }
    }

    /// The events the replication sent for `BUCKET`.
    fn events(&self) -> Vec<event::Name> {
        self.notices.0.lock().unwrap().iter().map(|args| args.event_name).collect()
    }

    /// The versions this node queued for another round.
    async fn queued_again(&self) -> Option<MRFReplicateEntry> {
        self.pool.mrf_save.receiver.lock().await.try_recv().ok()
    }

    /// How many versions this node counted as replicated for `arn`.
    fn replicated_count(&self, arn: &str) -> i64 {
        concrete_replication_stats(&self.app.repl).get_all().get(BUCKET).and_then(|bucket| bucket.stats.get(arn)).map(|stat| stat.replicated_count).unwrap_or(0)
    }

    /// The metadata of the stored version as the source holds it now.
    fn metadata_of(&self) -> HashMap<String, String> {
        self.objects.objects.lock().unwrap().get(OBJECT).expect("the version is stored at the source").user_defined.clone()
    }

    /// The writes of the source metadata this node attempted.
    fn metadata_writes(&self) -> Vec<(String, String)> {
        self.objects.metadata_writes.lock().unwrap().clone()
    }
}

/// The replication of one version of `BUCKET` over the node of the test.
async fn replicate(node: &Node, info: ReplicateObjectInfo) -> ReplicatedInfos {
    ObjectReplication { app: node.app, ctx: Ctx::background(), object_api: node.objects.clone() as Arc<dyn ObjectLayer>, info, status: replication::StatusType::default() }.run().await
}

#[tokio::test]
async fn a_new_version_is_sent_to_the_target_and_the_source_records_its_status() {
    let node = node_with(vec![Ok(accepted())]);
    node.store("");

    let infos = replicate(&node, node.task()).await;

    assert_eq!(infos.replication_status(), *replication::COMPLETED, "the version reached the only target of its bucket");
    assert_eq!(infos.targets[0].arn, ARN);
    let requests = node.wire.take_requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method(), Method::PUT, "the whole version is uploaded to the replica");
    assert_eq!(node.metadata_writes(), vec![(BUCKET.to_string(), OBJECT.to_string())], "the source records the outcome once");
    let recorded = format!("{ARN}=COMPLETED;");
let metadata = node.metadata_of();
    assert_eq!(metadata.get(xhttp::AMZ_BUCKET_REPLICATION_STATUS).map(String::as_str), Some("COMPLETED"), "the object carries the status a client reads");
    assert_eq!(metadata.get(&format!("{RESERVED_METADATA_PREFIX_LOWER}{REPLICATION_STATUS}")).map(String::as_str), Some(recorded.as_str()), "and the per target status the next attempt compares against");
    assert!(metadata.contains_key(&format!("{RESERVED_METADATA_PREFIX_LOWER}{REPLICATION_TIMESTAMP}")), "with the time the status was written");
    assert_eq!(node.replicated_count(ARN), 1, "the completed version is counted for its target");
    assert_eq!(node.events(), [event::OBJECT_REPLICATION_COMPLETE]);
    assert!(node.queued_again().await.is_none(), "a completed version is not queued again");
}

#[tokio::test]
async fn the_resync_of_a_version_the_replica_lost_records_the_reset_of_that_target() {
    let node = node_at(vec![Ok(missing_version()), Ok(accepted())], BucketConfigs::with_replication(BUCKET, config_to(&[ARN])), "reset-7");
    node.store(&format!("{ARN}=COMPLETED;"));
    let info = ReplicateObjectInfo { op_type: replication::EXISTING_OBJECT_REPLICATION_TYPE, replication_status_internal: format!("{ARN}=COMPLETED;"), ..node.task() };

    let infos = replicate(&node, info).await;

    assert!(infos.replication_resynced(), "the replica had lost a version the source held as completed");
    assert_eq!(infos.targets[0].resync_timestamp.split_once(';').unwrap().1, "reset-7", "the attempt is stamped with the reset it belongs to");
    let requests = node.wire.take_requests();
    assert_eq!(requests.len(), 2, "the replica is asked whether it holds the version before it is sent again");
    assert_eq!(requests[0].method(), Method::HEAD);
    assert_eq!(requests[1].method(), Method::PUT);
    assert_eq!(node.metadata_writes(), vec![(BUCKET.to_string(), OBJECT.to_string())], "the status did not change, but the reset stamp must still be recorded");
    assert_eq!(node.metadata_of().get(&target_reset_header(ARN)), Some(&infos.targets[0].resync_timestamp), "the reset stamp of the target is kept with the object");
    assert_eq!(node.replicated_count(ARN), 0, "a version already completed at this target is not counted as replicated twice");
    assert_eq!(node.events(), [event::OBJECT_REPLICATION_COMPLETE]);
}

#[tokio::test]
async fn a_version_already_recorded_as_completed_at_the_target_is_not_written_again() {
    let node = node_with(vec![Ok(accepted())]);
    node.store(&format!("{ARN}=COMPLETED;"));
    let info = ReplicateObjectInfo { replication_status_internal: format!("{ARN}=COMPLETED;"), ..node.task() };

    let infos = replicate(&node, info).await;

    assert_eq!(infos.replication_status(), *replication::COMPLETED);
    assert_eq!(node.wire.take_requests().len(), 1, "the queued task still sends the version it was given");
    assert!(node.metadata_writes().is_empty(), "the source already holds this exact status, so its metadata is not rewritten");
    assert_eq!(node.events(), [event::OBJECT_REPLICATION_COMPLETE]);
}

#[tokio::test]
async fn a_metadata_replication_of_a_replica_that_already_matches_sends_no_body() {
    let node = node_with(vec![Ok(replica_head())]);
    node.store(&format!("{ARN}=PENDING;"));
    let info = ReplicateObjectInfo { op_type: replication::METADATA_REPLICATION_TYPE, ..node.task() };

    let infos = replicate(&node, info).await;

    assert_eq!(infos.replication_status(), *replication::COMPLETED, "the replica holds the version, so the metadata round is done");
    assert_eq!(infos.targets[0].replication_action.0, REPLICATE_NONE.0, "nothing had to be copied");
    let requests = node.wire.take_requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method(), Method::HEAD, "only the comparison with the replica was made");
    assert_eq!(node.metadata_of().get(xhttp::AMZ_BUCKET_REPLICATION_STATUS).map(String::as_str), Some("COMPLETED"), "the source still moves its own record from PENDING to COMPLETED");
}

#[tokio::test]
async fn a_version_of_a_bucket_without_a_replication_config_is_reported_as_not_tracked() {
    let node = node_at(Vec::new(), BucketConfigs::default(), "");
    node.store("");

    let infos = replicate(&node, node.task()).await;

    assert!(infos.targets.is_empty(), "a bucket that lost its config has no target to send the version to");
    assert!(node.wire.take_requests().is_empty(), "the replica is never asked");
    assert!(node.metadata_writes().is_empty(), "nothing is recorded for a version that was never sent");
    assert_eq!(node.events(), [event::OBJECT_REPLICATION_NOT_TRACKED], "the owner is told the version is not tracked");
}

#[tokio::test]
async fn a_version_of_a_bucket_whose_config_cannot_be_read_is_reported_as_not_tracked() {
    let node = node_at(Vec::new(), BucketConfigs { unreadable: vec![BUCKET.into()], ..Default::default() }, "");
    node.store("");

    let infos = replicate(&node, node.task()).await;

    assert!(infos.targets.is_empty(), "a config this node cannot read decides nothing");
    assert_eq!(node.events(), [event::OBJECT_REPLICATION_NOT_TRACKED], "and the version is reported instead of dropped");
}

#[tokio::test]
async fn a_name_held_by_another_operation_is_queued_for_another_round() {
    let node = node_with(Vec::new());
    node.store("");
    let ctx = Ctx::background().child();
    ctx.cancel();

    let infos = ObjectReplication { app: node.app, ctx, object_api: node.objects.clone() as Arc<dyn ObjectLayer>, info: node.task(), status: replication::StatusType::default() }.run().await;

    assert!(infos.targets.is_empty(), "the version is not replicated while another operation holds its name");
    assert!(node.wire.take_requests().is_empty(), "nothing is sent to the replica");
    let entry = node.queued_again().await.expect("the version waits for another round instead of being dropped");
    assert_eq!((entry.bucket.as_str(), entry.object.as_str(), entry.version_id.as_str()), (BUCKET, OBJECT, VERSION), "the whole version is saved for the retry");
    assert_eq!(node.events(), [event::OBJECT_REPLICATION_NOT_TRACKED], "and the round that gave up says so");
}

#[tokio::test]
async fn a_target_this_node_has_no_client_for_is_reported_missing() {
    let node = node_at(vec![Ok(accepted())], BucketConfigs::with_replication(BUCKET, config_to(&[ARN, OTHER])), "");
    node.store("");

    let infos = replicate(&node, node.task()).await;

    assert_eq!(infos.targets.len(), 1, "only the target this node can reach was tried");
    assert_eq!(infos.replication_status(), *replication::COMPLETED, "the version that could be sent was sent");
    let events = node.events();
    assert_eq!(events.len(), 2);
    assert!(events.contains(&event::OBJECT_REPLICATION_NOT_TRACKED), "the target without a client is reported");
    assert!(events.contains(&event::OBJECT_REPLICATION_COMPLETE), "and the version that reached the other target is reported");
}

#[tokio::test]
async fn a_target_that_refuses_the_version_is_queued_for_another_round() {
    let node = node_with(vec![Ok(refused())]);
    node.store("");

    let infos = replicate(&node, node.task()).await;

    assert_eq!(infos.replication_status(), *replication::FAILED, "the replica refused the version");
    assert_eq!(node.metadata_writes(), vec![(BUCKET.to_string(), OBJECT.to_string())], "the failure is recorded at the source");
    assert_eq!(node.metadata_of().get(xhttp::AMZ_BUCKET_REPLICATION_STATUS).map(String::as_str), Some("FAILED"), "so a client reading the object sees that it is not replicated");
    let entry = node.queued_again().await.expect("the version is tried again later");
    assert_eq!((entry.bucket.as_str(), entry.object.as_str(), entry.version_id.as_str()), (BUCKET, OBJECT, VERSION));
    assert_eq!(entry.retry_count, 1, "the retry count keeps the queue from flooding while the target is down");
    assert_eq!(node.events(), [event::OBJECT_REPLICATION_FAILED]);
}

#[tokio::test]
async fn a_source_status_that_cannot_be_written_is_tried_again_and_then_queued() {
    let node = node_with(vec![Ok(accepted())]);
    node.store("");
    node.objects.refused_metadata.lock().unwrap().insert(OBJECT.into());

    let infos = replicate(&node, node.task()).await;

    assert_eq!(infos.replication_status(), *replication::COMPLETED, "the version itself did reach the replica");
    assert_eq!(node.metadata_writes().len(), 3, "the record of the outcome is tried three times before the node gives up");
    assert!(node.metadata_of().is_empty(), "a status that was never written leaves the stored object as it was");
    let entry = node.queued_again().await.expect("the version goes to the failed list so the retry does not wait for the scanner");
    assert_eq!((entry.bucket.as_str(), entry.object.as_str(), entry.version_id.as_str()), (BUCKET, OBJECT, VERSION), "the version whose status is missing is the one that is queued");
    assert_eq!(node.events(), [event::OBJECT_REPLICATION_COMPLETE], "the event still names the version as replicated, since the data is on the target");
}
