use super::*;

#[tokio::test]
async fn a_precondition_failure_at_the_target_keeps_the_version_completed() {
    let (app, _) = app_with_events();
    with_replication_state(app);
    let (target, wire) = remote(vec![reply(StatusCode::PRECONDITION_FAILED, &[("x-s3lite-error-code", "PreconditionFailed")], "")]);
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
    let (target, wire) = remote(vec![reply(StatusCode::NOT_FOUND, &[("x-s3lite-error-code", "NoSuchVersion")], ""), accepted()]);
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
    let (target, wire) = remote(vec![replica_head(), reply(StatusCode::INTERNAL_SERVER_ERROR, &[("x-s3lite-error-code", "InternalError")], "")]);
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
    let (target, wire) = remote(vec![reply(StatusCode::FORBIDDEN, &[("x-s3lite-error-code", "AccessDenied")], "")]);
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
    let (target, wire) = remote(vec![reply(StatusCode::NOT_FOUND, &[("x-s3lite-error-code", "NoSuchVersion")], ""), accepted()]);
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
