use super::*;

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
const OTHER: &str = "arn:s3lite:replication::east:replica-bucket";

/// A version of `BUCKET` that is a delete marker.
pub(super) fn marker(status: &str, internal: &str) -> ObjectInfo {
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
