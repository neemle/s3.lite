//! The replication of one delete (a delete marker or the purge of a version) driven the way a worker of the pool drives it: a bucket
//! without a configuration, a garbled decision, a refused lock, a marker that cannot be told current, targets nobody holds, and what a
//! target answers to the question whether it is ready for the marker.
use crate::object_run::{DATA, count, rules_naming};
use crate::prelude::*;
use crate::remote_s3::RemoteVersion;
use crate::replication::{Replication, SOURCE};
use s3lite_services::internal::bucket::replication as bucket_replication;
use s3lite_testkit::faulty_objects::FaultyObjects;

const UNHELD: &str = "arn:s3lite:replication::ffffffff-ffff-4fff-8fff-ffffffffffff:dst";

/// The delete of an object (a version) of the source as the delete handler hands it to the replication.
pub async fn delete_task(replication: &Replication, object: &str, version_id: &str) -> DeletedObjectReplicationInfo {
    let ctx = Ctx::background();
    let objects = replication.server.objects();
    let options = ObjectOptions { versioned: true, version_id: version_id.to_string(), ..Default::default() };
    let version = ObjectLayer::delete_object(&*objects, &ctx, SOURCE, object, options.clone()).await.expect("delete");
    let request = ObjectToDelete { object_v: ObjectV { object_name: object.to_string(), version_id: version_id.to_string(), ..Default::default() }, ..Default::default() };
    let decision = check_replicate_delete(replication.server.app, &ctx, &DeleteCheck { bucket: SOURCE, request: &request, version: &version, options: &options, lookup_error: None }).await;
    assert!(decision.replicate_any(), "the rule selects the delete of {object}");
    let purge = !version_id.is_empty();
    let replication_state = ReplicationState { replicate_decision_str: decision.string(), version_purge_status_internal: if purge { format!("{}=PENDING;", replication.arn) } else { String::new() }, ..Default::default() };
    DeletedObjectReplicationInfo {
        deleted_object: DeletedObject {
            delete_marker: version.delete_marker,
            delete_marker_version_id: if version.delete_marker { version.version_id.clone() } else { String::new() },
            object_name: object.to_string(),
            version_id: version_id.to_string(),
            delete_marker_m_time: DeleteMarkerMTime { time: Some(version.mod_time) },
            replication_state,
            ..Default::default()
        },
        bucket: SOURCE.to_string(),
        event_type: "replicate:delete".to_string(),
        op_type: bucket_replication::DELETE_REPLICATION_TYPE,
        ..Default::default()
    }
}

async fn run(replication: &Replication, task: DeletedObjectReplicationInfo) -> ReplicatedInfos {
    replicate_delete(replication.server.app, &Ctx::background(), task, replication.server.objects()).await
}

/// A source with an object that the target holds, and the task of the delete marker of it.
async fn marker_of_a_replicated_object(tag: &str) -> (Replication, DeletedObjectReplicationInfo) {
    let replication = Replication::start(tag).await;
    replication.put("obj", DATA).await;
    replication.wait_for_status("obj", "COMPLETED").await;
    let task = delete_task(&replication, "obj", "").await;
    (replication, task)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_of_a_bucket_without_a_usable_configuration_or_with_a_garbled_decision_is_reported_and_not_sent() {
    let (replication, task) = marker_of_a_replicated_object("del-no-config").await;
    let requests = replication.remote.fake.requests().len();
    replication.server.make_bucket("plain").await;
    for bucket in ["plain", "no-such-bucket"] {
        let mut other = task.clone();
        other.bucket = bucket.to_string();
        assert!(run(&replication, other).await.targets.is_empty(), "{bucket}");
    }
    let mut garbled = task.clone();
    garbled.deleted_object.replication_state.replicate_decision_str = "garbage".to_string();
    assert!(run(&replication, garbled).await.targets.is_empty());
    assert_eq!(replication.remote.fake.requests().len(), requests, "nothing was sent");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_whose_lock_is_refused_or_whose_marker_cannot_be_told_current_is_queued_for_a_retry() {
    let (replication, task) = marker_of_a_replicated_object("del-retry").await;
    let requests = replication.remote.fake.requests().len();
    let faulty = FaultyObjects::install(replication.server.app);
    faulty.fail("get_object_info");
    let infos = replicate_delete(replication.server.app, &Ctx::background(), task.clone(), faulty.clone()).await;
    assert!(infos.targets.is_empty());

    let refusing = FaultyObjects::install(replication.server.app);
    refusing.refuse_locks();
    let infos = replicate_delete(replication.server.app, &Ctx::background(), task, refusing.clone()).await;
    assert!(infos.targets.is_empty());
    assert_eq!(replication.remote.fake.requests().len(), requests, "nothing was sent");
}

/// A fresh marker of an object of its own: a run that sends nothing still removes the marker from the source.
async fn marker_of(replication: &Replication, object: &str) -> DeletedObjectReplicationInfo {
    replication.put(object, DATA).await;
    replication.wait_for_status(object, "COMPLETED").await;
    delete_task(replication, object, "").await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_for_other_targets_a_target_nobody_holds_and_a_delete_without_a_marker_are_decided_apart() {
    let (replication, task) = marker_of_a_replicated_object("del-targets").await;
    assert_eq!(delete_marker_creation_state(&replication.server.app.buckets, &Ctx::background(), replication.server.objects(), &task).await, CREATION_CURRENT);

    let mut declined = marker_of(&replication, "declined").await;
    declined.deleted_object.replication_state.replicate_decision_str = format!("{}=\"false;false;{};id\"", replication.arn, replication.arn);
    assert!(run(&replication, declined).await.targets.is_empty(), "the decision refuses the target");

    let mut elsewhere = task.clone();
    elsewhere.target_arn = "arn:s3lite:replication::other:dst".to_string();
    assert!(run(&replication, elsewhere).await.targets.is_empty(), "the delete names another target");

    let mut unheld = task.clone();
    unheld.deleted_object.replication_state.replicate_decision_str = format!("{UNHELD}=\"true;false;{UNHELD};id\"");
    assert!(run(&replication, unheld).await.targets.is_empty(), "the target of the decision is not held");

    let deletes = count(&replication, "DELETE");
    let mut without_marker = task;
    without_marker.deleted_object.delete_marker_version_id = String::new();
    let infos = run(&replication, without_marker).await;
    assert_eq!(infos.targets.len(), 1, "a delete that names no marker is sent without the check of the marker");
    assert!(count(&replication, "DELETE") > deletes);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_marker_the_target_holds_as_a_version_is_deleted_on_the_target() {
    let (replication, task) = marker_of_a_replicated_object("del-marker-head-ok").await;
    // the target answers the head of the marker with a version: the marker is still to be created there
    replication.remote.state.lock().versions.entry("obj".to_string()).or_default().push(RemoteVersion { version_id: task.deleted_object.delete_marker_version_id.clone(), data: DATA.to_vec(), ..Default::default() });
    let deletes = count(&replication, "DELETE");
    let infos = run(&replication, task).await;
    assert_eq!(infos.targets.len(), 1);
    assert!(count(&replication, "DELETE") > deletes);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_target_that_refuses_the_head_but_is_ready_for_the_marker_gets_the_delete_and_one_that_is_not_ready_fails() {
    let (replication, task) = marker_of_a_replicated_object("del-ready").await;
    replication.remote.fail_always("HEAD", "/dst/obj", 403, "AccessDenied");
    let deletes = count(&replication, "DELETE");
    let infos = run(&replication, task.clone()).await;
    assert_eq!(infos.targets[0].replication_status, *bucket_replication::FAILED);
    assert_eq!(count(&replication, "DELETE"), deletes, "a target that is not ready for the marker is not asked to create it");

    replication.remote.clear_failures();
    replication.remote.fail_always_ready("HEAD", "/dst/obj", 403, "AccessDenied");
    let infos = run(&replication, task).await;
    assert_eq!(infos.targets.len(), 1);
    assert!(count(&replication, "DELETE") > deletes, "a target that says it is ready gets the marker");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_naming_a_target_nobody_holds_has_no_delete_to_send() {
    let replication = Replication::start("del-orphan").await;
    let metadata = replication.server.app.buckets.bucket_metadata_sys.read().clone().expect("bucket metadata system");
    replication.server.make_bucket("orphan").await;
    metadata.update(&Ctx::background(), "orphan", "replication.xml", rules_naming(UNHELD).into_bytes()).await.expect("stored as it is");
    let task = DeletedObjectReplicationInfo {
        deleted_object: DeletedObject { object_name: "obj".to_string(), replication_state: ReplicationState { replicate_decision_str: format!("{UNHELD}=\"true;false;{UNHELD};id\""), ..Default::default() }, ..Default::default() },
        bucket: "orphan".to_string(),
        op_type: bucket_replication::DELETE_REPLICATION_TYPE,
        ..Default::default()
    };
    let infos = run(&replication, task).await;
    assert!(infos.targets.is_empty());
}
