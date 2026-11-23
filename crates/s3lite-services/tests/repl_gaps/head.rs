//! The heal of the replication of an object the target may already hold: the target is asked for the version, and what it
//! answers decides whether nothing, the metadata or the whole version is sent.
use crate::bed::{decision_for, info_of};
use s3lite_bucket_rules::domain::bucket_rules::replication;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_replication::bucket_replication::{queue_replication_heal, schedule_replication};
use s3lite_service_core::cmd::{BucketMetadataRegistry, ObjectDeleter, ObjectIO};
use s3lite_types::cmd::ObjectInfo;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use crate::remote_s3::RemoteVersion;
use crate::replication::{Replication, SOURCE, eventually};
use s3lite_types::reloc::replication::REPLICATION_STATUS;
use s3lite_services::internal::bucket::replication as bucket_replication;
use s3lite_services::internal::http as xhttp;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use std::collections::HashMap;

const DATA: &[u8] = b"the data of the version";

/// 2024-01-02 03:04:05 UTC: the time the scripted remote reports for every version it holds.
fn reported_time() -> s3lite_time::Timestamp {
    s3lite_time::Timestamp(chrono::DateTime::from_timestamp(1_704_164_645, 0).unwrap())
}

fn defined(entries: &[(&str, &str)]) -> HashMap<String, String> {
    entries.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
}

/// An object of the source whose first replication was refused: its status is FAILED, the target has nothing, and the
/// refusal is lifted. The time of the object is the one the remote reports, so that a replica compares equal.
async fn failed_object(tag: &str, extra: &[(&str, &str)]) -> (Replication, ObjectInfo) {
    let replication = Replication::start(tag).await;
    replication.remote.fail_always("PUT", "/dst/obj", 403, "AccessDenied");
    let mut user_defined = defined(&[("content-type", "text/plain")]);
    user_defined.extend(defined(extra));
    let options = ObjectOptions { versioned: true, m_time: reported_time(), user_defined, ..Default::default() };
    let stored = replication.server.put_object_with(SOURCE, "obj", DATA, options).await.expect("put");
    let decision = decision_for(&replication.server, "obj").await;
    schedule_replication(replication.server.app, &Ctx::background(), stored.clone(), decision, bucket_replication::OBJECT_REPLICATION_TYPE).await;
    replication.wait_for_status("obj", "FAILED").await;
    replication.remote.clear_failures();
    (replication, stored)
}

/// The replica as an earlier attempt that lost its status may have left it on the target.
fn replica_of(stored: &ObjectInfo, headers: &[(&str, &str)]) -> RemoteVersion {
    let mut all: Vec<(String, String)> = vec![("content-type".to_string(), "text/plain".to_string())];
    all.extend(headers.iter().map(|(name, value)| (name.to_string(), value.to_string())));
    RemoteVersion { version_id: stored.version_id.clone(), data: DATA.to_vec(), headers: all, ..Default::default() }
}

async fn heal(replication: &Replication) {
    queue_replication_heal(replication.server.app, &Ctx::background(), SOURCE, info_of(&replication.server, "obj").await, 0).await;
}

fn count(replication: &Replication, method: &str) -> usize {
    replication.remote.fake.requests().iter().filter(|request| request.method == method).count()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_replica_the_target_already_holds_completes_the_replication_without_sending_anything() {
    let (replication, stored) = failed_object("head-in-sync", &[]).await;
    replication.remote.state.lock().versions.entry("obj".to_string()).or_default().push(replica_of(&stored, &[]));
    let puts = count(&replication, "PUT");

    heal(&replication).await;
    replication.wait_for_status("obj", "COMPLETED").await;
    assert_eq!(count(&replication, "PUT"), puts, "the target had the version as it is: nothing is sent");
    assert_eq!(replication.remote.versions("obj").len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_replica_with_other_metadata_than_the_source_gets_the_metadata_in_a_copy_over_itself() {
    let legal_hold_stamp = format!("{RESERVED_METADATA_PREFIX_LOWER}{OBJECT_LOCK_LEGAL_HOLD_TIMESTAMP}");
    let retention_stamp = format!("{RESERVED_METADATA_PREFIX_LOWER}{OBJECT_LOCK_RETENTION_TIMESTAMP}");
    let extra = [
        ("x-amz-meta-color", "blue"),
        (xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD, "ON"),
        (xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, "2030-01-01T00:00:00Z"),
        (retention_stamp.as_str(), "2024-02-03T04:05:06Z"),
        (legal_hold_stamp.as_str(), "2024-03-04T05:06:07Z"),
    ];
    let (replication, stored) = failed_object("head-metadata", &extra).await;
    replication.remote.state.lock().versions.entry("obj".to_string()).or_default().push(replica_of(&stored, &[]));
    let puts = count(&replication, "PUT");

    heal(&replication).await;
    replication.wait_for_status("obj", "COMPLETED").await;
    assert_eq!(replication.remote.versions("obj").len(), 1, "the version was not sent again");
    assert_eq!(count(&replication, "PUT"), puts + 1);
    let copy = replication.remote.fake.requests().into_iter().rfind(|request| request.method == "PUT" && request.header("x-amz-copy-source").is_some()).expect("a copy request");
    assert_eq!(copy.header("x-amz-meta-color"), Some("blue"), "the metadata of the source goes with the copy: {:?}", copy.headers);
    assert_eq!(copy.header("x-amz-tagging-directive"), Some("REPLACE"));
    assert_eq!(copy.header("content-type"), Some("text/plain"));
    assert_eq!(copy.header("x-amz-object-lock-legal-hold"), Some("ON"));
    assert_eq!(copy.header(&xhttp::SRV_SOURCE_REPLICATION_REQUEST.to_ascii_lowercase()), Some("true"), "the target is told that the copy is a replication");
    let stamp = |name: &str| copy.header(&name.to_ascii_lowercase()).map(str::to_string);
    assert!(stamp(xhttp::SRV_SOURCE_OBJECT_RETENTION_TIMESTAMP).is_some_and(|value| value.starts_with("2024-02-03T04:05:06")), "the stamp the object keeps wins over the time of the object: {:?}", copy.headers);
    assert!(stamp(xhttp::SRV_SOURCE_OBJECT_LEGAL_HOLD_TIMESTAMP).is_some_and(|value| value.starts_with("2024-03-04T05:06:07")), "{:?}", copy.headers);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lock_without_a_stamp_of_its_own_is_copied_with_the_time_of_the_object() {
    let extra = [(xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD, "ON"), (xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, "2030-01-01T00:00:00Z")];
    let (replication, stored) = failed_object("head-lock-time", &extra).await;
    replication.remote.state.lock().versions.entry("obj".to_string()).or_default().push(replica_of(&stored, &[]));
    heal(&replication).await;
    replication.wait_for_status("obj", "COMPLETED").await;
    let copy = replication.remote.fake.requests().into_iter().rfind(|request| request.method == "PUT" && request.header("x-amz-copy-source").is_some()).expect("a copy request");
    for name in [xhttp::SRV_SOURCE_OBJECT_RETENTION_TIMESTAMP, xhttp::SRV_SOURCE_OBJECT_LEGAL_HOLD_TIMESTAMP] {
        let value = copy.header(&name.to_ascii_lowercase()).unwrap_or_default();
        assert!(value.starts_with("2024-01-02T03:04:05"), "{name} is the time of the object: {value:?}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tagging_stamp_that_is_not_a_time_fails_the_metadata_copy_before_it_is_sent() {
    let stamp = format!("{RESERVED_METADATA_PREFIX_LOWER}{TAGGING_TIMESTAMP}");
    let (replication, stored) = failed_object("head-bad-stamp", &[(stamp.as_str(), "not a time")]).await;
    replication.remote.state.lock().versions.entry("obj".to_string()).or_default().push(replica_of(&stored, &[]));
    let puts = count(&replication, "PUT");
    heal(&replication).await;
    eventually("the head of the heal", || count(&replication, "HEAD") > 0).await;
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert_eq!(count(&replication, "PUT"), puts, "no copy was sent");
    assert_eq!(replication.status_of("obj").await, "FAILED");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_metadata_copy_the_target_refuses_leaves_the_replication_failed() {
    let (replication, stored) = failed_object("head-copy-refused", &[("x-amz-meta-color", "blue")]).await;
    replication.remote.state.lock().versions.entry("obj".to_string()).or_default().push(replica_of(&stored, &[]));
    replication.remote.fail_always("PUT", "/dst/obj", 403, "AccessDenied");
    heal(&replication).await;
    eventually("the copy request", || count(&replication, "PUT") >= 2).await;
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert_eq!(replication.status_of("obj").await, "FAILED");

    replication.remote.clear_failures();
    heal(&replication).await;
    replication.wait_for_status("obj", "COMPLETED").await;
    assert_eq!(count(&replication, "PUT"), 3, "the first attempt, the refused copy and the copy");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_target_that_refuses_the_head_keeps_the_replication_failed_and_is_asked_again_later() {
    let (replication, stored) = failed_object("head-refused", &[]).await;
    replication.remote.state.lock().versions.entry("obj".to_string()).or_default().push(replica_of(&stored, &[]));
    replication.remote.fail_always("HEAD", "/dst/obj", 403, "AccessDenied");
    let puts = count(&replication, "PUT");
    heal(&replication).await;
    eventually("the head of the heal", || count(&replication, "HEAD") > 0).await;
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert_eq!(replication.status_of("obj").await, "FAILED", "the target did not say what it has: nothing is concluded");
    assert_eq!(count(&replication, "PUT"), puts, "and nothing is sent");

    replication.remote.clear_failures();
    heal(&replication).await;
    replication.wait_for_status("obj", "COMPLETED").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_the_target_holds_as_a_delete_marker_is_sent_again_whole() {
    let (replication, stored) = failed_object("head-marker", &[]).await;
    replication.remote.state.lock().versions.entry("obj".to_string()).or_default().push(RemoteVersion { version_id: stored.version_id.clone(), delete_marker: true, ..Default::default() });
    heal(&replication).await;
    replication.wait_for_status("obj", "COMPLETED").await;
    assert_eq!(replication.remote.latest("obj").expect("the replica was sent").data, DATA);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_null_version_the_source_changed_after_the_replica_is_left_alone_by_the_heal_of_an_existing_object() {
    let replication = Replication::start("head-null-version").await;
    // an object the replication never saw: stored in the bucket without handing it to the replication
    replication.server.put_object(SOURCE, "obj", DATA).await;
    let versioned = ObjectOptions { versioned: true, ..Default::default() };
    let info = ObjectLayer::get_object_info(&*replication.server.objects(), &Ctx::background(), SOURCE, "obj", versioned).await.expect("object info");
    assert_eq!(info.version_id, "null", "the version of an object stored without a version ID, read from a versioned bucket");
    replication.remote.state.lock().versions.entry("obj".to_string()).or_default().push(RemoteVersion { version_id: "null".to_string(), data: b"older".to_vec(), ..Default::default() });
    let puts = count(&replication, "PUT");

    queue_replication_heal(replication.server.app, &Ctx::background(), SOURCE, info, 0).await;
    replication.wait_for_status("obj", "COMPLETED").await;
    assert_eq!(count(&replication, "PUT"), puts, "the source version is not sent over the replica");
    assert_eq!(replication.remote.versions("obj")[0].data, b"older");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_heal_of_a_delete_marker_the_replication_never_saw_sends_it_to_the_target() {
    let replication = Replication::start("head-delete-marker").await;
    replication.put("obj", DATA).await;
    replication.wait_for_status("obj", "COMPLETED").await;
    // the marker is written to the bucket without handing it to the replication
    let marker = ObjectLayer::delete_object(&*replication.server.objects(), &Ctx::background(), SOURCE, "obj", ObjectOptions { versioned: true, ..Default::default() }).await.expect("delete marker");
    assert!(marker.delete_marker);

    queue_replication_heal(replication.server.app, &Ctx::background(), SOURCE, marker.clone(), 0).await;
    eventually("the delete marker on the remote", || replication.remote.versions("obj").last().is_some_and(|version| version.delete_marker)).await;
    assert_eq!(replication.remote.versions("obj").last().unwrap().version_id, marker.version_id, "the marker keeps the version ID it has at the source");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_replica_in_sync_is_recorded_as_completed_for_an_object_whose_replication_was_pending() {
    let status_key = format!("{RESERVED_METADATA_PREFIX_LOWER}{REPLICATION_STATUS}");
    let replication = Replication::start("head-pending").await;
    let pending = format!("{}=PENDING;", replication.arn);
    let user_defined = defined(&[("content-type", "text/plain"), (status_key.as_str(), pending.as_str())]);
    let options = ObjectOptions { versioned: true, m_time: reported_time(), user_defined, ..Default::default() };
    let stored = replication.server.put_object_with(SOURCE, "obj", DATA, options).await.expect("put");
    assert_eq!(replication.status_of("obj").await, "PENDING");
    replication.remote.state.lock().versions.entry("obj".to_string()).or_default().push(replica_of(&stored, &[]));
    let puts = count(&replication, "PUT");
    heal(&replication).await;
    replication.wait_for_status("obj", "COMPLETED").await;
    assert_eq!(count(&replication, "PUT"), puts, "nothing was sent");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn lock_stamps_that_are_not_times_fall_back_to_the_time_of_the_object() {
    let legal_hold_stamp = format!("{RESERVED_METADATA_PREFIX_LOWER}{OBJECT_LOCK_LEGAL_HOLD_TIMESTAMP}");
    let retention_stamp = format!("{RESERVED_METADATA_PREFIX_LOWER}{OBJECT_LOCK_RETENTION_TIMESTAMP}");
    let extra = [
        (xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD, "ON"),
        (xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, "2030-01-01T00:00:00Z"),
        (retention_stamp.as_str(), "not a time"),
        (legal_hold_stamp.as_str(), "not a time either"),
    ];
    let (replication, stored) = failed_object("head-bad-lock-stamps", &extra).await;
    replication.remote.state.lock().versions.entry("obj".to_string()).or_default().push(replica_of(&stored, &[]));
    heal(&replication).await;
    replication.wait_for_status("obj", "COMPLETED").await;
    let copy = replication.remote.fake.requests().into_iter().rfind(|request| request.method == "PUT" && request.header("x-amz-copy-source").is_some()).expect("a copy request");
    for name in [xhttp::SRV_SOURCE_OBJECT_RETENTION_TIMESTAMP, xhttp::SRV_SOURCE_OBJECT_LEGAL_HOLD_TIMESTAMP] {
        let value = copy.header(&name.to_ascii_lowercase()).unwrap_or_default();
        assert!(value.starts_with("2024-01-02T03:04:05"), "{name} is the time of the object when the stamp is none: {value:?}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_heal_of_an_object_without_a_time_or_of_a_bucket_without_replication_queues_nothing() {
    let replication = Replication::start("head-skipped").await;
    let (app, ctx) = (replication.server.app, Ctx::background());
    replication.server.make_bucket("plain").await;
    let plain = replication.server.put_object("plain", "obj", DATA).await;
    let unreplicated = replication.server.put_object(SOURCE, "obj", DATA).await;
    queue_replication_heal(app, &ctx, "plain", plain, 0).await;
    queue_replication_heal(app, &ctx, SOURCE, ObjectInfo { mod_time: s3lite_time::Timestamp::default(), ..unreplicated }, 0).await;
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert!(replication.remote.latest("obj").is_none() && count(&replication, "PUT") == 0, "nothing was sent");
}
