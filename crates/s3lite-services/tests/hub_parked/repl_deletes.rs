//! The replication of deletes, called the way the pool calls it: what a delete marker and a version purge do at the target, what
//! is left out and why, and what the decision of a delete rests on.
use anyhow::anyhow;
use s3lite_types::cmd::{HTTPRangeSpecMethods, ObjectInfo};
use s3lite_types::cmd::endpoint::url;
use s3lite_types::reloc::replication::{ReplicateDecision, new_replicate_target_decision};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_crypto::internal::crypto::Type;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_service_core::cmd::{AppState, BucketMetadataRegistry, BucketMetadataStore, ObjectDeleter};
use s3lite_service_core::cmd::hub_ports::{
    NotificationRules, NotificationTargets, RemoteTargetAdministration, RemoteTargetCatalog,
    RemoteTargetHealth,
};
use s3lite_service_core::cmd::replication_types::ReplicatedTargetInfo;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_replication::ReplicationStateSlots;
use s3lite_replication::bucket_replication::{
    BucketTargetSysSlot, DeleteCheck, DeletedObjectReplicationInfo, check_replicate_delete,
    replicate_delete,
};
use s3lite_replication::bucket_replication_utils::ReplicatedInfos;
use s3lite_ports::ports::locking::NetLocker;
use super::repl_bed::{Replication, SOURCE};
use s3lite_notify::internal::event::target;
use s3lite_services::internal::bucket::replication;
use s3lite_ctx::Ctx;
use s3lite_types::reloc::usage::{ObjectToDelete, ObjectV};
use std::time::Duration;

/// The one target of the answer.
fn only(infos: &ReplicatedInfos) -> &ReplicatedTargetInfo {
    assert_eq!(infos.targets.len(), 1, "one target was tried");
    &infos.targets[0]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_marker_is_replicated_with_its_version_and_a_second_call_finds_the_marker_at_the_target() {
    let bed = Replication::start("repl-del-marker").await;
    bed.put("obj", b"data").await;
    let deletion = bed.deletion("obj", "").await;
    let marker_version = deletion.deleted_object.delete_marker_version_id.clone();

    let infos = bed.replicate_delete(deletion.clone()).await;
    assert_eq!(only(&infos).replication_status, *replication::COMPLETED);
    let marker = bed.remote.versions("obj").into_iter().last().expect("the marker at the target");
    assert!(marker.delete_marker);
    assert_eq!(marker.version_id, marker_version, "the marker keeps its version");

    let again = bed.replicate_delete(deletion).await;
    assert_eq!(only(&again).replication_status, *replication::COMPLETED, "the target refuses a read of a marker version, which says the marker is there");
    assert_eq!(bed.remote.versions("obj").iter().filter(|version| version.delete_marker).count(), 1, "no second marker");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_purge_removes_the_version_of_the_target() {
    let bed = Replication::start("repl-del-purge").await;
    let info = bed.put("obj", b"data").await;
    bed.remote.state.lock().versions.entry("obj".to_string()).or_default().push(super::repl_bed::remote_s3::RemoteVersion { version_id: info.version_id.clone(), data: b"data".to_vec(), ..Default::default() });
    let deletion = bed.deletion("obj", &info.version_id).await;

    let infos = bed.replicate_delete(deletion).await;
    assert_eq!(only(&infos).version_purge_status, *replication::VERSION_PURGE_COMPLETE);
    assert!(bed.remote.versions("obj").is_empty(), "the version is gone from the target");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_of_a_bucket_without_a_configuration_or_with_a_garbled_decision_replicates_nothing() {
    let bed = Replication::start("repl-del-none").await;
    bed.server.make_bucket("plain").await;
    let deletion = bed.deletion("obj", "").await;
    let before = bed.requests().len();

    let without_configuration = DeletedObjectReplicationInfo { bucket: "plain".to_string(), ..deletion.clone() };
    assert!(bed.replicate_delete(without_configuration).await.targets.is_empty());

    let mut garbled = deletion;
    garbled.deleted_object.replication_state.replicate_decision_str = "garbage".to_string();
    assert!(bed.replicate_delete(garbled).await.targets.is_empty());
    assert_eq!(bed.requests().len(), before, "the target was not asked");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_whose_object_lock_is_held_is_given_up_with_its_context_and_queued_again() {
    let bed = Replication::start("repl-del-lock").await;
    let deletion = bed.deletion("locked", "").await;
    let before = bed.requests().len();
    let lock = bed.objects().new_ns_lock(SOURCE, &["/[replicate]/locked"]);
    let held = lock.get_lock(&Ctx::background(), &bed.server.app.infra.operation_timeout).await.expect("the lock is free");

    let waiting = Ctx::background().with_timeout(Duration::from_millis(500));
    let infos = replicate_delete(bed.server.app, &waiting, deletion, bed.objects()).await;
    lock.unlock_exclusive(held);
    assert!(infos.targets.is_empty());
    assert_eq!(bed.requests().len(), before, "the target was not asked");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_creation_of_a_marker_that_is_no_longer_current_at_the_source_is_dropped() {
    let bed = Replication::start("repl-del-stale").await;
    let ctx = Ctx::background();

    // the marker was purged while the task waited
    bed.put("gone", b"data").await;
    let purged = bed.deletion("gone", "").await;
    let marker_version = purged.deleted_object.delete_marker_version_id.clone();
    let options = ObjectOptions { versioned: true, version_id: marker_version, ..Default::default() };
    ObjectLayer::delete_object(&*bed.objects(), &ctx, SOURCE, "gone", options).await.expect("the marker is purged");
    let before = bed.requests().len();
    assert!(bed.replicate_delete(purged.clone()).await.targets.is_empty());

    // the version the task names is not a marker
    let live = bed.put("live", b"data").await;
    let mut not_a_marker = purged;
    not_a_marker.deleted_object.object_name = "live".to_string();
    not_a_marker.deleted_object.delete_marker_version_id = live.version_id;
    assert!(bed.replicate_delete(not_a_marker).await.targets.is_empty());
    assert_eq!(bed.requests().len(), before, "the target was not asked");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_target_that_is_unknown_or_not_named_by_the_delete_is_left_out() {
    let bed = Replication::start("repl-del-targets").await;
    let deletion = bed.deletion("obj", "").await;
    let before = bed.requests().len();

    let mut unknown = deletion.clone();
    let mut decision = ReplicateDecision::default();
    decision.set(new_replicate_target_decision("arn:unknown:replication::missing:dst", true, false));
    unknown.deleted_object.replication_state.replicate_decision_str = decision.string();
    assert!(bed.replicate_delete(unknown).await.targets.is_empty(), "a target without a client is reported and skipped");

    let other = DeletedObjectReplicationInfo { target_arn: "arn:other".to_string(), ..deletion };
    assert!(bed.replicate_delete(other).await.targets.is_empty(), "a resync of another target does not touch this one");
    assert_eq!(bed.requests().len(), before, "the target was not asked");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_the_target_refuses_is_recorded_as_failed_with_its_error() {
    let bed = Replication::start("repl-del-refused").await;
    bed.remote.fail_always("DELETE", "/dst/obj", 403, "AccessDenied");
    let deletion = bed.deletion("obj", "").await;
    let infos = bed.replicate_delete(deletion).await;
    let target = only(&infos);
    assert_eq!(target.replication_status, *replication::FAILED);
    assert!(target.err.is_some());

    bed.remote.clear_failures();
    bed.remote.fail_always("HEAD", "/dst/second", 403, "AccessDenied");
    let second = bed.deletion("second", "").await;
    let infos = bed.replicate_delete(second).await;
    assert_eq!(only(&infos).replication_status, *replication::FAILED, "a target that cannot say whether it has the marker is not asked to delete");
    assert!(bed.requests_of("DELETE").iter().all(|request| !request.contains("second")));

    let info = bed.put("purged", b"data").await;
    bed.remote.clear_failures();
    bed.remote.fail_always("DELETE", "/dst/purged", 403, "AccessDenied");
    let purge = bed.deletion("purged", &info.version_id).await;
    let infos = bed.replicate_delete(purge).await;
    assert_eq!(only(&infos).version_purge_status, *replication::VERSION_PURGE_FAILED);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_target_that_is_offline_is_not_asked_and_the_delete_is_recorded_as_failed() {
    let bed = Replication::start("repl-del-offline").await;
    let slot = &bed.server.app.repl.bucket_target_sys;
    let url = slot.get_remote_target_client(SOURCE, &bed.arn).expect("the client of the target").endpoint_url();
    bed.remote.state.lock().health_status = 503;
    for _ in 0..300 {
        slot.mark_offline(&url);
        if slot.is_offline(&url) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(slot.is_offline(&url), "the target is offline");
    let deletion = bed.deletion("obj", "").await;
    let before = bed.requests_of("DELETE").len();

    let infos = bed.replicate_delete(deletion).await;
    let target = only(&infos);
    assert_eq!(target.replication_status, *replication::FAILED);
    assert!(target.err.as_ref().is_some_and(|error| error.to_string().contains("offline")));
    assert_eq!(bed.requests_of("DELETE").len(), before, "the offline target was not asked");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_that_the_source_records_as_replicated_is_not_sent_again_unless_it_is_an_existing_object_replication() {
    let bed = Replication::start_with("repl-del-done", |target| target.reset_id = "reset-1".to_string()).await;
    let mut deletion = bed.deletion("obj", "").await;
    deletion.deleted_object.replication_state.targets.insert(bed.arn.clone(), replication::COMPLETED.clone());
    let infos = bed.replicate_delete(deletion.clone()).await;
    assert_eq!(only(&infos).replication_status, *replication::COMPLETED);
    assert!(bed.requests_of("DELETE").is_empty(), "nothing was sent");

    let existing = DeletedObjectReplicationInfo { op_type: replication::EXISTING_OBJECT_REPLICATION_TYPE, ..deletion };
    let infos = bed.replicate_delete(existing).await;
    let target = only(&infos);
    assert_eq!(target.replication_status, *replication::COMPLETED);
    assert!(target.resync_timestamp.ends_with(";reset-1"), "a resynced delete records the reset it belongs to: {}", target.resync_timestamp);
    assert_eq!(bed.requests_of("DELETE").len(), 1, "the existing object replication sends it all the same");

    let info = bed.put("purged", b"data").await;
    let mut purge = bed.deletion("purged", &info.version_id).await;
    purge.deleted_object.replication_state.purge_targets.insert(bed.arn.clone(), replication::VERSION_PURGE_COMPLETE.clone());
    let before = bed.requests_of("DELETE").len();
    let infos = bed.replicate_delete(purge).await;
    assert_eq!(only(&infos).version_purge_status, *replication::VERSION_PURGE_COMPLETE);
    assert_eq!(bed.requests_of("DELETE").len(), before, "a purge that is complete is not sent again");
}

fn request_of(object: &str) -> ObjectToDelete {
    ObjectToDelete { object_v: ObjectV { object_name: object.to_string(), version_id: String::new(), ..Default::default() }, ..Default::default() }
}

/// What the delete of the object `obj` of the bucket is decided to replicate, for the version the lookup found (or failed to find).
async fn decision(app: &'static AppState, bucket: &str, version: &ObjectInfo, options: &ObjectOptions, lookup_error: Option<&anyhow::Error>) -> ReplicateDecision {
    check_replicate_delete(app, &Ctx::background(), &DeleteCheck { bucket, request: &request_of("obj"), version, options, lookup_error }).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_decision_for_a_delete_rests_on_the_rule_the_lookup_and_the_target() {
    let bed = Replication::start("repl-del-decision").await;
    let app = bed.server.app;
    let versioned = ObjectOptions { versioned: true, ..Default::default() };
    let found = ObjectInfo::default();

    assert!(!decision(app, "nobucket", &found, &versioned, None).await.replicate_any(), "no configuration, no replication");
    assert!(!decision(app, SOURCE, &found, &ObjectOptions { replication_request: true, ..versioned.clone() }, None).await.replicate_any(), "a replicated request is not replicated again");
    assert!(!decision(app, SOURCE, &found, &ObjectOptions::default(), None).await.replicate_any(), "an unversioned delete leaves nothing to replicate");
    assert!(decision(app, SOURCE, &found, &versioned, None).await.replicate_any(), "the version was found: the rule decides");

    let missing = anyhow::anyhow!("the version is not there");
    let tracked = ObjectInfo { delete_marker: true, replication_status_internal: format!("{}=PENDING;", bed.arn), ..Default::default() };
    assert!(decision(app, SOURCE, &tracked, &versioned, Some(&missing)).await.replicate_any(), "a marker the source tracks is replicated");
    assert!(decision(app, SOURCE, &ObjectInfo { delete_marker: true, ..Default::default() }, &versioned, Some(&missing)).await.replicate_any(), "so is a marker the rule selects");
    assert!(!decision(app, SOURCE, &found, &versioned, Some(&missing)).await.replicate_any(), "nothing is known of a version that is not there");
    let pending = ObjectInfo { version_purge_status: replication::VERSION_PURGE_PENDING.clone(), ..Default::default() };
    assert!(decision(app, SOURCE, &pending, &versioned, Some(&missing)).await.replicate_any(), "a purge that is pending is tried again");
    let complete = ObjectInfo { version_purge_status: replication::VERSION_PURGE_COMPLETE.clone(), ..Default::default() };
    assert!(!decision(app, SOURCE, &complete, &versioned, Some(&missing)).await.replicate_any(), "a purge that is complete is not");

    bed.targets().update_all_targets(SOURCE, None);
    assert!(!decision(app, SOURCE, &found, &versioned, None).await.replicate_any(), "a target without a client is not replicated to");
}
