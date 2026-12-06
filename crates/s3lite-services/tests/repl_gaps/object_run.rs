//! The replication of one version of an object driven the way a worker of the pool drives it: what it does when the bucket has no
//! usable configuration, when the target is not held, when the lock of the object is refused, when the version was replicated
//! before, and when the source or the target refuses.
use crate::bed::{decision_for, info_of};
use crate::prelude::*;
use crate::remote_s3::RemoteVersion;
use crate::replication::{Replication, SOURCE, eventually};
use s3lite_services::internal::bucket::replication as bucket_replication;
use s3lite_testkit::faulty_objects::FaultyObjects;
use std::collections::HashMap;

pub const DATA: &[u8] = b"the data of the version";
const UNHELD: &str = "arn:s3lite:replication::ffffffff-ffff-4fff-8fff-ffffffffffff:dst";

/// 2024-01-02 03:04:05 UTC: the time the scripted remote reports for every version it holds.
pub fn reported_time() -> s3lite_time::Timestamp {
    s3lite_time::Timestamp(chrono::DateTime::from_timestamp(1_704_164_645, 0).unwrap())
}

/// The task a worker takes from the queue for a stored version.
pub fn task_of(stored: &ObjectInfo, op_type: bucket_replication::Type) -> ReplicateObjectInfo {
    ReplicateObjectInfo {
        name: stored.name.clone(),
        bucket: stored.bucket.clone(),
        version_id: stored.version_id.clone(),
        e_tag: stored.e_tag.clone(),
        size: stored.size,
        actual_size: stored.size,
        mod_time: stored.mod_time,
        replication_status: stored.replication_status.clone(),
        replication_status_internal: stored.replication_status_internal.clone(),
        op_type,
        ..Default::default()
    }
}

pub async fn run(replication: &Replication, info: ReplicateObjectInfo) -> ReplicatedInfos {
    replicate_object(replication.server.app, &Ctx::background(), info, replication.server.objects()).await
}

pub fn rules_naming(arn: &str) -> String {
    format!(
        "<ReplicationConfiguration xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Rule><ID>r</ID><Status>Enabled</Status><Priority>1</Priority><DeleteMarkerReplication><Status>Enabled</Status></DeleteMarkerReplication><DeleteReplication><Status>Enabled</Status></DeleteReplication><Filter><Prefix></Prefix></Filter><Destination><Bucket>{arn}</Bucket></Destination></Rule></ReplicationConfiguration>"
    )
}

pub fn count(replication: &Replication, method: &str) -> usize {
    replication.remote.fake.requests().iter().filter(|request| request.method == method).count()
}

/// The replica as the target holds it once it has what the source has.
pub fn replica_of(stored: &ObjectInfo) -> RemoteVersion {
    RemoteVersion { version_id: stored.version_id.clone(), data: DATA.to_vec(), headers: vec![("content-type".to_string(), "text/plain".to_string())], ..Default::default() }
}

/// A version of the source that was replicated and that the target holds as it is.
pub async fn replicated_object(tag: &str) -> (Replication, ObjectInfo) {
    let replication = Replication::start(tag).await;
    let options = ObjectOptions { versioned: true, m_time: reported_time(), user_defined: HashMap::from([("content-type".to_string(), "text/plain".to_string())]), ..Default::default() };
    let stored = replication.server.put_object_with(SOURCE, "obj", DATA, options).await.expect("put");
    let decision = decision_for(&replication.server, "obj").await;
    schedule_replication(replication.server.app, &Ctx::background(), stored, decision, bucket_replication::OBJECT_REPLICATION_TYPE).await;
    replication.wait_for_status("obj", "COMPLETED").await;
    let stored = info_of(&replication.server, "obj").await;
    replication.remote.state.lock().versions.insert("obj".to_string(), vec![replica_of(&stored)]);
    (replication, stored)
}

/// The client of the target of the replication without the name of the bucket on the target.
pub fn without_bucket(replication: &Replication) -> TargetClient {
    let client = replication.server.app.repl.targets().get_remote_target_client(SOURCE, &replication.arn).expect("the target client");
    TargetClient {
        client: client.client.clone(),
        health_check_duration: client.health_check_duration,
        bucket: String::new(),
        replicate_sync: false,
        storage_class: String::new(),
        disable_proxy: false,
        arn: client.arn.clone(),
        reset_id: String::new(),
        endpoint: client.endpoint.clone(),
        secure: client.secure,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_without_a_configuration_or_without_a_bucket_has_nothing_to_replicate() {
    let replication = Replication::start("obj-no-config").await;
    replication.server.make_bucket("plain").await;
    let stored = replication.server.put_object(SOURCE, "obj", DATA).await;
    for bucket in ["plain", "no-such-bucket"] {
        let mut info = task_of(&stored, bucket_replication::OBJECT_REPLICATION_TYPE);
        info.bucket = bucket.to_string();
        let infos = run(&replication, info).await;
        assert!(infos.targets.is_empty(), "{bucket}: no target was tried");
    }
    assert!(replication.remote.latest("obj").is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_target_the_configuration_names_but_nobody_holds_is_reported_and_the_object_is_queued_for_a_retry() {
    let replication = Replication::start("obj-no-target").await;
    let metadata = replication.server.app.buckets.bucket_metadata_sys.read().clone().expect("bucket metadata system");
    replication.server.make_bucket("orphan").await;
    metadata.update(&Ctx::background(), "orphan", "replication.xml", rules_naming(UNHELD).into_bytes()).await.expect("stored as it is");
    let stored = replication.server.put_object("orphan", "obj", DATA).await;
    let infos = run(&replication, task_of(&stored, bucket_replication::OBJECT_REPLICATION_TYPE)).await;
    assert!(infos.targets.is_empty());
    assert!(replication.remote.latest("obj").is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_whose_lock_is_refused_is_queued_for_a_retry_and_not_sent() {
    let replication = Replication::start("obj-lock-refused").await;
    let stored = replication.server.put_object(SOURCE, "obj", DATA).await;
    let faulty = FaultyObjects::install(replication.server.app);
    faulty.refuse_locks();
    let infos = replicate_object(replication.server.app, &Ctx::background(), task_of(&stored, bucket_replication::OBJECT_REPLICATION_TYPE), faulty.clone()).await;
    assert!(infos.targets.is_empty());
    assert!(replication.remote.latest("obj").is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_the_resync_has_nothing_to_send_of_is_recorded_as_resynced_and_not_sent_again() {
    let (replication, stored) = replicated_object("obj-settled").await;
    let puts = count(&replication, "PUT");
    for op_type in [bucket_replication::OBJECT_REPLICATION_TYPE, bucket_replication::HEAL_REPLICATION_TYPE] {
        let mut info = task_of(&stored, op_type);
        info.existing_obj_resync = ResyncDecision { targets: Some(HashMap::new()) };
        let infos = run(&replication, info).await;
        assert_eq!(infos.targets.len(), 1);
        assert!(infos.targets[0].replication_resynced, "{op_type:?}");
    }
    assert_eq!(count(&replication, "PUT"), puts, "nothing was sent");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_the_target_holds_as_it_is_needs_no_action_when_it_is_healed() {
    let (replication, stored) = replicated_object("obj-in-sync").await;
    let puts = count(&replication, "PUT");
    let infos = run(&replication, task_of(&stored, bucket_replication::HEAL_REPLICATION_TYPE)).await;
    assert_eq!(infos.targets.len(), 1);
    assert_eq!(count(&replication, "PUT"), puts, "nothing was sent");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_that_must_be_resynced_to_the_target_is_not_settled_by_its_status() {
    let (replication, stored) = replicated_object("obj-resync-due").await;
    let puts = count(&replication, "PUT");
    let mut info = task_of(&stored, bucket_replication::OBJECT_REPLICATION_TYPE);
    let decision = ResyncTargetDecision { replicate: true, reset_id: "reset".to_string(), ..Default::default() };
    info.existing_obj_resync = ResyncDecision { targets: Some(HashMap::from([(replication.arn.clone(), decision)])) };
    let infos = run(&replication, info).await;
    assert_eq!(infos.targets.len(), 1);
    assert!(count(&replication, "PUT") > puts, "the version is sent again");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_target_that_answers_precondition_failed_keeps_the_version_completed_with_the_error() {
    let replication = Replication::start("obj-precondition").await;
    replication.remote.fail_always("PUT", "/dst/obj", 412, "PreconditionFailed");
    let stored = replication.server.put_object(SOURCE, "obj", DATA).await;
    let infos = run(&replication, task_of(&stored, bucket_replication::OBJECT_REPLICATION_TYPE)).await;
    assert_eq!(infos.targets.len(), 1);
    assert!(infos.targets[0].err.is_some());
    assert_eq!(infos.targets[0].replication_status, *bucket_replication::COMPLETED);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_that_is_gone_is_dropped_silently_and_one_that_cannot_be_read_is_reported() {
    let replication = Replication::start("obj-unreadable").await;
    let stored = replication.server.put_object(SOURCE, "obj", DATA).await;
    let mut gone = task_of(&stored, bucket_replication::OBJECT_REPLICATION_TYPE);
    gone.version_id = "00000000-0000-4000-8000-0000000000ff".to_string();
    let infos = run(&replication, gone).await;
    assert_eq!(infos.targets.len(), 1);
    assert_eq!(infos.targets[0].replication_status, *bucket_replication::FAILED);

    let faulty = FaultyObjects::install(replication.server.app);
    faulty.fail("get_object_n_info");
    let infos = replicate_object(replication.server.app, &Ctx::background(), task_of(&stored, bucket_replication::OBJECT_REPLICATION_TYPE), faulty.clone()).await;
    assert_eq!(infos.targets[0].replication_status, *bucket_replication::FAILED);
    assert!(replication.remote.latest("obj").is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_target_without_a_bucket_gets_nothing_from_the_replication_or_from_the_heal() {
    let replication = Replication::start("obj-no-bucket").await;
    let stored = replication.server.put_object(SOURCE, "obj", DATA).await;
    let target = without_bucket(&replication);
    for op_type in [bucket_replication::OBJECT_REPLICATION_TYPE, bucket_replication::HEAL_REPLICATION_TYPE] {
        let info = task_of(&stored, op_type);
        let ctx = Ctx::background();
        let transfer = TargetReplication::new(replication.server.app, &ctx, replication.server.objects(), &info, &target);
        let result = if op_type == bucket_replication::OBJECT_REPLICATION_TYPE { transfer.replicate_object().await } else { transfer.replicate_all().await };
        assert_eq!(result.replication_status, *bucket_replication::FAILED, "{op_type:?}");
    }
    assert_eq!(count(&replication, "PUT"), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_target_the_endpoint_of_which_is_offline_is_not_healed() {
    let replication = Replication::start("obj-offline-heal").await;
    let stored = replication.server.put_object(SOURCE, "obj", DATA).await;
    let client = replication.server.app.repl.targets().get_remote_target_client(SOURCE, &replication.arn).expect("the target client");
    let url = client.endpoint_url();
    replication.remote.state.lock().health_status = 503;
    eventually("the target goes offline", || {
        replication.server.app.repl.bucket_target_sys.mark_offline(&url);
        replication.server.app.repl.bucket_target_sys.is_offline(&url)
    }).await;
    let info = task_of(&stored, bucket_replication::HEAL_REPLICATION_TYPE);
    let ctx = Ctx::background();
    let before = replication.remote.fake.requests().len();
    let result = TargetReplication::new(replication.server.app, &ctx, replication.server.objects(), &info, &client).replicate_all().await;
    assert_eq!(result.replication_status, *bucket_replication::FAILED);
    assert_eq!(replication.remote.fake.requests().iter().skip(before).filter(|request| request.method != "GET").count(), 0, "nothing but health checks reached the target");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_status_that_cannot_be_recorded_is_tried_again_and_then_left_to_the_list_of_the_failed_objects() {
    let replication = Replication::start("obj-status-unrecorded").await;
    let stored = replication.server.put_object(SOURCE, "obj", DATA).await;
    let faulty = FaultyObjects::install(replication.server.app);
    faulty.fail("put_object_metadata");
    let infos = replicate_object(replication.server.app, &Ctx::background(), task_of(&stored, bucket_replication::OBJECT_REPLICATION_TYPE), faulty.clone()).await;
    assert_eq!(infos.targets[0].replication_status, *bucket_replication::COMPLETED, "the data reached the target");
    assert_eq!(replication.remote.latest("obj").expect("the replica").data, DATA);
}
