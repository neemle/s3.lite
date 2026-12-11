use super::*;

pub(super) const SOURCE: &str = "source-bucket";
pub(super) const BODY: &[u8] = b"hello";
const E_TAG: &str = "5d41402abc4b2a76b9719d911017c592";
/// The bytes an encrypted version is stored with: more than the plaintext it came from.
pub(super) const ENCRYPTED: &[u8] = b"012345678";

pub(super) fn source_object() -> ObjectInfo {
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

pub(super) fn task() -> ReplicateObjectInfo {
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
pub(super) fn stored() -> Arc<SourceObjects> {
    let layer = Arc::new(SourceObjects::default());
    layer.store(source_object(), BODY);
    layer
}

pub(super) fn replica_head() -> http::Response<s3lite_kernel::domain::kernel::roundtrip::ReqBody> {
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

pub(super) fn accepted() -> http::Response<s3lite_kernel::domain::kernel::roundtrip::ReqBody> {
    reply(StatusCode::OK, &[("etag", "\"5d41402abc4b2a76b9719d911017c592\"")], "")
}

pub(super) async fn send(app: &'static AppState, info: &ReplicateObjectInfo, layer: Arc<SourceObjects>, target: &TargetClient) -> ReplicatedTargetInfo {
    let ctx = Ctx::background();
    TargetReplication::new(app, &ctx, layer as Arc<dyn ObjectLayer>, info, target).replicate_object().await
}

/// The registry learns an endpoint from its first probe; only after that can a failure mark it offline.
pub(super) async fn mark_offline(app: &'static AppState, target: &TargetClient) {
    app.repl.bucket_target_sys.is_offline(&target.endpoint_url());
    tokio::task::yield_now().await;
    app.repl.bucket_target_sys.mark_offline(&target.endpoint_url());
}

pub(super) async fn heal(app: &'static AppState, info: &ReplicateObjectInfo, layer: Arc<SourceObjects>, target: &TargetClient) -> ReplicatedTargetInfo {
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
    assert_eq!(requests[0].headers()["x-s3lite-source-replication-request"], "true");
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
    let (target, wire) = remote(vec![reply(StatusCode::INTERNAL_SERVER_ERROR, &[("x-s3lite-error-code", "InternalError")], "")]);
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
