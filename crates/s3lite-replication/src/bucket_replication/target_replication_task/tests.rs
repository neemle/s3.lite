//! One version to one target: what a replication sends, what it refuses to send, and what it records about the attempt.
use super::*;
use crate::bucket_replication::object_doubles_tests::{with_replication_state, SourceObjects};
use crate::bucket_replication::target_workflow_tests::{app_with_events, remote, remote_down, reply, ARN, OBJECT, TARGET_PATH, VERSION};
use crate::internal::bucket::replication;
use crate::internal::event;
use crate::{ObjectInfo, ObjectLayer, ReplicateObjectInfo, TargetClient};
use http::{Method, StatusCode};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
use std::sync::Arc;

const SOURCE: &str = "source-bucket";
const BODY: &[u8] = b"hello";
const E_TAG: &str = "5d41402abc4b2a76b9719d911017c592";
/// The bytes an encrypted version is stored with: more than the plaintext it came from.
const ENCRYPTED: &[u8] = b"012345678";

fn source_object() -> ObjectInfo {
    ObjectInfo {
        bucket: SOURCE.into(),
        name: OBJECT.into(),
        version_id: VERSION.into(),
        mod_time: Timestamp::from_secs_nanos(1_700_000_000, 0),
        size: BODY.len() as i64,
        e_tag: E_TAG.into(),
        content_type: "text/csv".into(),
        ..Default::default()
    }
}

fn task() -> ReplicateObjectInfo {
    ReplicateObjectInfo {
        bucket: SOURCE.into(),
        name: OBJECT.into(),
        version_id: VERSION.into(),
        size: BODY.len() as i64,
        actual_size: BODY.len() as i64,
        op_type: replication::OBJECT_REPLICATION_TYPE,
        ..Default::default()
    }
}

/// The source layer holding the one version that is to be replicated.
fn stored() -> Arc<SourceObjects> {
    let layer = Arc::new(SourceObjects::default());
    layer.store(source_object(), BODY);
    layer
}

fn replica_head() -> http::Response<s3lite_kernel::domain::kernel::roundtrip::ReqBody> {
    reply(
        StatusCode::OK,
        &[
            ("last-modified", "Tue, 14 Nov 2023 22:13:20 GMT"),
            ("etag", "\"5d41402abc4b2a76b9719d911017c592\""),
            ("content-type", "text/csv"),
            ("content-length", "5"),
            ("x-amz-version-id", VERSION),
        ],
        "",
    )
}

fn accepted() -> http::Response<s3lite_kernel::domain::kernel::roundtrip::ReqBody> {
    reply(StatusCode::OK, &[("etag", "\"5d41402abc4b2a76b9719d911017c592\"")], "")
}

async fn send(app: &'static AppState, info: &ReplicateObjectInfo, layer: Arc<SourceObjects>, target: &TargetClient) -> ReplicatedTargetInfo {
    let ctx = Ctx::background();
    TargetReplication::new(app, &ctx, layer as Arc<dyn ObjectLayer>, info, target).replicate_object().await
}

/// The registry learns an endpoint from its first probe; only after that can a failure mark it offline.
async fn mark_offline(app: &'static AppState, target: &TargetClient) {
    app.repl.bucket_target_sys.is_offline(&target.endpoint_url());
    tokio::task::yield_now().await;
    app.repl.bucket_target_sys.mark_offline(&target.endpoint_url());
}

async fn heal(app: &'static AppState, info: &ReplicateObjectInfo, layer: Arc<SourceObjects>, target: &TargetClient) -> ReplicatedTargetInfo {
    let ctx = Ctx::background();
    TargetReplication::new(app, &ctx, layer as Arc<dyn ObjectLayer>, info, target).replicate_all().await
}

#[tokio::test]
async fn a_new_version_is_uploaded_to_the_target_and_recorded_completed() {
    let (app, notices) = app_with_events();
    with_replication_state(app);
    let (target, wire) = remote(vec![accepted()]);
    let layer = stored();
    let info = task();
    let result = send(app, &info, layer.clone(), &target).await;

    assert_eq!(result.replication_status, replication::COMPLETED.clone());
    assert_eq!(result.replication_action.0, REPLICATE_ALL.0);
    assert_eq!(result.size, BODY.len() as i64);
    assert_eq!(result.arn, ARN);
    assert!(result.err.is_none(), "{:?}", result.err);
    assert!(!result.replication_resynced, "a new version is not a resync");
    assert!(result.duration > std::time::Duration::ZERO, "the attempt is timed");
    assert_eq!(result.endpoint, "replica.example.test");
    assert!(result.secure);

    let requests = wire.take_requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method(), Method::PUT);
    assert_eq!(requests[0].uri().path(), TARGET_PATH);
    assert!(requests[0].body().starts_with(BODY), "the body of the source version is sent");
    assert_eq!(requests[0].headers()["x-minio-source-replication-request"], "true");
    assert_eq!(requests[0].headers()["x-amz-replication-status"], "REPLICA");
    assert!(layer.closed.load(std::sync::atomic::Ordering::SeqCst), "the read of the source is closed");
    assert!(notices.0.lock().unwrap().is_empty(), "a completed replication reports nothing");
}

#[tokio::test]
async fn a_resync_of_an_existing_object_records_the_reset_stamp_of_the_target() {
    let (app, _) = app_with_events();
    with_replication_state(app);
    let (mut target, wire) = remote(vec![accepted()]);
    target.reset_id = "reset-7".into();
    let info = ReplicateObjectInfo { op_type: replication::EXISTING_OBJECT_REPLICATION_TYPE, ..task() };
    let result = send(app, &info, stored(), &target).await;

    assert_eq!(result.replication_status, replication::COMPLETED.clone());
    assert!(result.replication_resynced);
    let stamp = result.resync_timestamp;
    let (date, reset) = stamp.split_once(';').expect("the stamp carries the reset id");
    assert_eq!(reset, "reset-7");
    assert!(date.contains("202"), "the stamp is an HTTP date: {date}");
    assert_eq!(wire.take_requests().len(), 1);
}

#[tokio::test]
async fn a_small_object_to_a_throttled_target_is_sent_under_a_deadline() {
    let (app, _) = app_with_events();
    with_replication_state(app);
    app.repl.bucket_monitor.set_bandwidth_limit(SOURCE, ARN, 1024);
    let (target, wire) = remote(vec![accepted()]);
    let layer = stored();
    let result = send(app, &task(), layer.clone(), &target).await;

    assert_eq!(result.replication_status, replication::COMPLETED.clone());
    assert_eq!(wire.take_requests().len(), 1);
    assert!(layer.closed.load(std::sync::atomic::Ordering::SeqCst));
}

#[tokio::test]
async fn a_version_the_target_already_resynced_is_not_sent_again() {
    let (app, notices) = app_with_events();
    with_replication_state(app);
    let (target, wire) = remote(vec![]);
    let info = ReplicateObjectInfo {
        replication_status_internal: format!("{ARN}=COMPLETED;"),
        existing_obj_resync: ResyncDecision { targets: Some(HashMap::from([(ARN.to_string(), ResyncTargetDecision { replicate: false, ..Default::default() })])) },
        ..task()
    };
    let result = send(app, &info, stored(), &target).await;

    assert_eq!(result.replication_status, replication::COMPLETED.clone());
    assert!(result.replication_resynced);
    assert_eq!(result.prev_replication_status, replication::COMPLETED.clone());
    assert!(wire.take_requests().is_empty());
    assert!(notices.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn an_offline_target_ends_the_attempt_and_reports_the_version() {
    let (app, notices) = app_with_events();
    with_replication_state(app);
    let (target, wire) = remote(vec![]);
    mark_offline(app, &target).await;
    let layer = stored();
    let result = send(app, &task(), layer.clone(), &target).await;

    assert_eq!(result.replication_status, replication::FAILED.clone());
    assert_eq!(result.prev_replication_status, replication::StatusType::default(), "the version never mentions this target");
    assert!(wire.take_requests().is_empty(), "an offline target is not asked");
    assert!(layer.reads.lock().unwrap().is_empty(), "the source is not even read");
    let events = notices.0.lock().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_name, event::OBJECT_REPLICATION_NOT_TRACKED);
    assert_eq!(events[0].object.version_id, VERSION);
}

#[tokio::test]
async fn a_source_that_cannot_be_read_reports_the_version_as_not_tracked() {
    let (app, notices) = app_with_events();
    with_replication_state(app);
    let (target, wire) = remote(vec![]);
    let layer = stored();
    layer.unreadable.lock().unwrap().insert(OBJECT.to_string());
    let result = send(app, &task(), layer.clone(), &target).await;

    assert_eq!(result.replication_status, replication::FAILED.clone());
    assert!(wire.take_requests().is_empty());
    assert!(layer.closed.load(std::sync::atomic::Ordering::SeqCst) == false, "nothing was read to close");
    let events = notices.0.lock().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_name, event::OBJECT_REPLICATION_NOT_TRACKED);
}

#[tokio::test]
async fn a_source_version_that_is_gone_is_left_without_an_event() {
    let (app, notices) = app_with_events();
    with_replication_state(app);
    let (target, wire) = remote(vec![]);
    let layer = stored();
    layer.missing_versions.lock().unwrap().insert(OBJECT.to_string());
    let result = send(app, &task(), layer, &target).await;

    assert_eq!(result.replication_status, replication::FAILED.clone());
    assert!(wire.take_requests().is_empty());
    assert!(notices.0.lock().unwrap().is_empty(), "a version that is gone is not a lost replication");
}

#[tokio::test]
async fn a_target_without_a_destination_bucket_sends_nothing() {
    let (app, notices) = app_with_events();
    with_replication_state(app);
    let (mut target, wire) = remote(vec![]);
    target.bucket = String::new();
    let result = send(app, &task(), stored(), &target).await;

    assert_eq!(result.replication_status, replication::FAILED.clone());
    assert!(wire.take_requests().is_empty());
    let events = notices.0.lock().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_name, event::OBJECT_REPLICATION_NOT_TRACKED);
}

#[tokio::test]
async fn a_compressed_version_without_a_recorded_size_is_not_sent() {
    let (app, notices) = app_with_events();
    with_replication_state(app);
    let (target, wire) = remote(vec![]);
    let layer = Arc::new(SourceObjects::default());
    let mut object = source_object();
    object.user_defined.insert(format!("{RESERVED_METADATA_PREFIX}compression"), "s2".into());
    layer.store(object, BODY);
    let result = send(app, &task(), layer, &target).await;

    assert_eq!(result.replication_status, replication::FAILED.clone());
    assert!(wire.take_requests().is_empty());
    let events = notices.0.lock().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_name, event::OBJECT_REPLICATION_NOT_TRACKED);
}

#[tokio::test]
async fn an_upload_the_target_refuses_marks_the_version_failed() {
    let (app, notices) = app_with_events();
    with_replication_state(app);
    let (target, wire) = remote(vec![reply(StatusCode::INTERNAL_SERVER_ERROR, &[("x-minio-error-code", "InternalError")], "")]);
    let result = send(app, &task(), stored(), &target).await;

    assert_eq!(result.replication_status, replication::FAILED.clone());
    let error = result.err.expect("the refusal of the target is carried");
    assert_eq!(s3c::to_error_response(&error).code, "InternalError");
    assert!(!app.repl.bucket_target_sys.is_offline(&target.endpoint_url()), "a server error is not a downed host");
    assert_eq!(wire.take_requests().len(), 1);
    assert!(notices.0.lock().unwrap().is_empty(), "the failure is recorded on the version, not as not tracked");
}

#[tokio::test]
async fn a_target_whose_host_is_down_is_marked_offline() {
    let (app, _) = app_with_events();
    with_replication_state(app);
    let (target, wire) = remote_down();
    let result = send(app, &task(), stored(), &target).await;

    assert_eq!(result.replication_status, replication::FAILED.clone());
    assert!(result.err.is_some());
    assert!(app.repl.bucket_target_sys.is_offline(&target.endpoint_url()), "the next attempt must not knock again");
    assert_eq!(wire.take_requests().len(), 1);
}

#[tokio::test]
async fn a_precondition_failure_at_the_target_keeps_the_version_completed() {
    let (app, _) = app_with_events();
    with_replication_state(app);
    let (target, wire) = remote(vec![reply(StatusCode::PRECONDITION_FAILED, &[("x-minio-error-code", "PreconditionFailed")], "")]);
    let result = send(app, &task(), stored(), &target).await;

    assert_eq!(result.replication_status, replication::COMPLETED.clone(), "the target already holds the version");
    assert!(result.err.is_some(), "the answer is still reported");
    assert_eq!(wire.take_requests().len(), 1);
}

#[tokio::test]
async fn an_ssec_version_is_sent_with_the_size_it_is_stored_with() {
    let (app, notices) = app_with_events();
    with_replication_state(app);
    let (target, wire) = remote(vec![accepted()]);
    let layer = Arc::new(SourceObjects::default());
    let mut object = source_object();
    object.user_defined.insert(crate::internal::crypto::META_SEALED_KEY_SSEC.into(), "sealed".into());
    object.user_defined.insert(format!("{RESERVED_METADATA_PREFIX}actual-size"), "not-a-number".into());
    layer.store(object, BODY);
    let result = send(app, &task(), layer, &target).await;

    assert_eq!(result.replication_status, replication::COMPLETED.clone());
    assert_eq!(result.size, BODY.len() as i64, "the ciphertext size goes to the target, not the plaintext one");
    assert_eq!(wire.take_requests().len(), 1);
    assert!(notices.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_compressed_ssec_version_is_refused_before_anything_is_sent() {
    let (app, notices) = app_with_events();
    with_replication_state(app);
    let (target, wire) = remote(vec![]);
    let layer = Arc::new(SourceObjects::default());
    let mut object = source_object();
    object.user_defined.insert(crate::internal::crypto::META_SEALED_KEY_SSEC.into(), "sealed".into());
    object.user_defined.insert(format!("{RESERVED_METADATA_PREFIX}compression"), "s2".into());
    layer.store(object, BODY);
    let result = send(app, &task(), layer, &target).await;

    assert_eq!(result.replication_status, replication::FAILED.clone());
    let error = result.err.expect("the refusal is carried");
    assert!(error.to_string().contains("compressed SSE-C"), "{error}");
    assert!(wire.take_requests().is_empty(), "no wrong replica is attempted");
    let events = notices.0.lock().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_name, event::OBJECT_REPLICATION_NOT_TRACKED);
}

const COPY_RESULT: &str = "<CopyObjectResult><ETag>\"5d41402abc4b2a76b9719d911017c592\"</ETag><LastModified>2023-11-14T22:13:20Z</LastModified></CopyObjectResult>";

/// The stored version that records a replication status for the target.
fn stored_with_status(status: &str) -> Arc<SourceObjects> {
    let layer = Arc::new(SourceObjects::default());
    let mut object = source_object();
    object.replication_status_internal = format!("{ARN}={status};");
    layer.store(object, BODY);
    layer
}

#[tokio::test]
async fn a_heal_of_a_replica_that_matches_records_no_action() {
    let (app, notices) = app_with_events();
    with_replication_state(app);
    let (target, wire) = remote(vec![replica_head()]);
    let result = heal(app, &task(), stored_with_status("PENDING"), &target).await;

    assert_eq!(result.replication_status, replication::COMPLETED.clone());
    assert_eq!(result.replication_action.0, REPLICATE_NONE.0);
    assert_eq!(result.prev_replication_status, replication::PENDING.clone(), "the status of the stored version is the previous one");
    let requests = wire.take_requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method(), Method::HEAD);
    assert!(notices.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_heal_of_a_matching_replica_of_a_version_with_no_recorded_status_records_no_action() {
    let (app, notices) = app_with_events();
    with_replication_state(app);
    let (target, wire) = remote(vec![replica_head()]);
    let result = heal(app, &task(), stored(), &target).await;

    assert_eq!(result.replication_status, replication::COMPLETED.clone(), "the replica holds the version, so the version is replicated");
    assert_eq!(result.replication_action.0, REPLICATE_METADATA.0, "nothing is recorded as an action for a version the target never appeared in");
    assert!(result.err.is_none(), "{:?}", result.err);
    assert_eq!(wire.take_requests().len(), 1);
    assert!(notices.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_heal_of_a_missing_replica_uploads_the_whole_version() {
    let (app, notices) = app_with_events();
    with_replication_state(app);
    let (target, wire) = remote(vec![reply(StatusCode::NOT_FOUND, &[("x-minio-error-code", "NoSuchVersion")], ""), accepted()]);
    let result = heal(app, &task(), stored(), &target).await;

    assert_eq!(result.replication_action.0, REPLICATE_ALL.0);
    assert_eq!(result.replication_status, replication::COMPLETED.clone());
    let requests = wire.take_requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].method(), Method::HEAD);
    assert_eq!(requests[1].method(), Method::PUT);
    assert!(requests[1].body().starts_with(BODY));
    assert!(notices.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_heal_of_a_replica_that_only_lacks_metadata_sends_a_copy() {
    let (app, notices) = app_with_events();
    with_replication_state(app);
    let (target, wire) = remote(vec![replica_head(), reply(StatusCode::OK, &[], COPY_RESULT)]);
    let layer = Arc::new(SourceObjects::default());
    let mut object = source_object();
    object.user_tags = "state=published".into();
    layer.store(object, BODY);
    let result = heal(app, &task(), layer, &target).await;

    assert_eq!(result.replication_action.0, REPLICATE_METADATA.0);
    assert_eq!(result.replication_status, replication::COMPLETED.clone());
    assert!(result.err.is_none(), "{:?}", result.err);
    let requests = wire.take_requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].method(), Method::PUT);
    assert_eq!(requests[1].headers()["x-amz-copy-source"], format!("replica-bucket/{OBJECT}?versionId={VERSION}"));
    assert_eq!(requests[1].headers()["x-amz-tagging"], "state=published");
    assert!(requests[1].body().is_empty(), "the data of the replica is not sent again");
    assert!(notices.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_refused_metadata_copy_marks_the_version_failed() {
    let (app, notices) = app_with_events();
    with_replication_state(app);
    let (target, wire) = remote(vec![replica_head(), reply(StatusCode::INTERNAL_SERVER_ERROR, &[("x-minio-error-code", "InternalError")], "")]);
    let layer = Arc::new(SourceObjects::default());
    let mut object = source_object();
    object.user_defined.insert("x-amz-meta-owner".into(), "reports".into());
    layer.store(object, BODY);
    let result = heal(app, &task(), layer, &target).await;

    assert_eq!(result.replication_status, replication::FAILED.clone());
    assert_eq!(result.replication_action.0, REPLICATE_METADATA.0);
    let error = result.err.expect("the refusal of the copy is carried");
    assert_eq!(s3c::to_error_response(&error).code, "InternalError");
    assert_eq!(wire.take_requests().len(), 2);
    assert!(notices.0.lock().unwrap().is_empty(), "the failure is recorded on the version, not as not tracked");
}

#[tokio::test]
async fn a_head_the_target_refuses_leaves_the_version_failed() {
    let (app, notices) = app_with_events();
    with_replication_state(app);
    let (target, wire) = remote(vec![reply(StatusCode::FORBIDDEN, &[("x-minio-error-code", "AccessDenied")], "")]);
    let result = heal(app, &task(), stored(), &target).await;

    assert_eq!(result.replication_status, replication::FAILED.clone());
    let error = result.err.expect("the answer of the target is kept");
    assert_eq!(s3c::to_error_response(&error).code, "AccessDenied");
    let requests = wire.take_requests();
    assert_eq!(requests.len(), 1, "no upload is attempted after a refused HEAD");
    assert_eq!(requests[0].method(), Method::HEAD);
    let events = notices.0.lock().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_name, event::OBJECT_REPLICATION_NOT_TRACKED);
}

#[tokio::test]
async fn an_offline_target_ends_a_heal_before_the_source_is_read() {
    let (app, notices) = app_with_events();
    with_replication_state(app);
    let (target, wire) = remote(vec![]);
    mark_offline(app, &target).await;
    let layer = stored();
    let result = heal(app, &task(), layer.clone(), &target).await;

    assert_eq!(result.replication_status, replication::FAILED.clone());
    assert_eq!(result.replication_action.0, REPLICATE_METADATA.0, "a heal is a metadata heal until the target answers");
    assert!(wire.take_requests().is_empty());
    assert!(layer.reads.lock().unwrap().is_empty(), "the source is not even read");
    let events = notices.0.lock().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_name, event::OBJECT_REPLICATION_NOT_TRACKED);
}

#[tokio::test]
async fn a_heal_of_a_version_the_resync_settled_asks_the_target_nothing() {
    let (app, notices) = app_with_events();
    with_replication_state(app);
    let (target, wire) = remote(vec![]);
    let info = ReplicateObjectInfo {
        existing_obj_resync: ResyncDecision { targets: Some(HashMap::from([(ARN.to_string(), ResyncTargetDecision { replicate: false, ..Default::default() })])) },
        ..task()
    };
    let result = heal(app, &info, stored_with_status("COMPLETED"), &target).await;

    assert_eq!(result.replication_status, replication::COMPLETED.clone());
    assert!(result.replication_resynced);
    assert!(wire.take_requests().is_empty());
    assert!(notices.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_heal_of_a_compressed_version_without_a_recorded_size_is_not_sent() {
    let (app, notices) = app_with_events();
    with_replication_state(app);
    let (target, wire) = remote(vec![]);
    let layer = Arc::new(SourceObjects::default());
    let mut object = source_object();
    object.user_defined.insert(format!("{RESERVED_METADATA_PREFIX}compression"), "s2".into());
    layer.store(object, BODY);
    let result = heal(app, &task(), layer, &target).await;

    assert_eq!(result.replication_status, replication::FAILED.clone());
    assert!(wire.take_requests().is_empty(), "the target is not even asked");
    let events = notices.0.lock().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_name, event::OBJECT_REPLICATION_NOT_TRACKED);
}

#[tokio::test]
async fn a_heal_without_a_destination_bucket_asks_the_target_nothing() {
    let (app, notices) = app_with_events();
    with_replication_state(app);
    let (mut target, wire) = remote(vec![]);
    target.bucket = String::new();
    let result = heal(app, &task(), stored(), &target).await;

    assert_eq!(result.replication_status, replication::FAILED.clone());
    assert!(wire.take_requests().is_empty());
    let events = notices.0.lock().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_name, event::OBJECT_REPLICATION_NOT_TRACKED);
}

#[tokio::test]
async fn a_heal_of_an_encrypted_version_sends_the_size_it_is_stored_with() {
    let (app, notices) = app_with_events();
    with_replication_state(app);
    let (target, wire) = remote(vec![reply(StatusCode::NOT_FOUND, &[("x-minio-error-code", "NoSuchVersion")], ""), accepted()]);
    let layer = Arc::new(SourceObjects::default());
    let mut object = source_object();
    object.user_defined.insert(crate::internal::crypto::META_SEALED_KEY_SSEC.into(), "sealed".into());
    object.user_defined.insert(format!("{RESERVED_METADATA_PREFIX}actual-size"), "5".into());
    object.size = ENCRYPTED.len() as i64;
    layer.store(object, ENCRYPTED);
    let result = heal(app, &task(), layer, &target).await;

    assert_eq!(result.replication_action.0, REPLICATE_ALL.0);
    assert_eq!(result.replication_status, replication::COMPLETED.clone(), "{:?}", result.err);
    assert_eq!(result.size, ENCRYPTED.len() as i64, "the ciphertext size goes to the target, not the plaintext one");
    assert_eq!(wire.take_requests().len(), 2);
    assert!(notices.0.lock().unwrap().is_empty());
}
