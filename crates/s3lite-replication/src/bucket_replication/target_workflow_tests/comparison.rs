use super::*;
use crate::{ObjectInfo, ReplicateObjectInfo};
use http::Method;
use s3lite_time::Timestamp;
use crate::ErrorCodeMapExt;
use s3lite_types::reloc::api_errors::{ERROR_CODES, ERR_SSE_ENCRYPTED_OBJECT};
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;

fn source() -> ObjectInfo {
    ObjectInfo {
        bucket: "source-bucket".into(),
        name: OBJECT.into(),
        version_id: VERSION.into(),
        mod_time: Timestamp::from_secs_nanos(1_700_000_000, 0),
        size: 5,
        e_tag: "5d41402abc4b2a76b9719d911017c592".into(),
        content_type: "text/csv".into(),
        ..Default::default()
    }
}

fn task() -> ReplicateObjectInfo {
    ReplicateObjectInfo {
        bucket: "source-bucket".into(),
        name: OBJECT.into(),
        version_id: VERSION.into(),
        op_type: replication::OBJECT_REPLICATION_TYPE,
        ..Default::default()
    }
}

fn replica_head() -> Response<ReqBody> {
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

#[tokio::test]
async fn a_matching_replica_completes_the_pending_source_status_without_uploading() {
    let (app, _) = app_with_events();
    let (target, wire) = remote(vec![replica_head()]);
    let mut source = source();
    source.replication_status_internal = format!("{ARN}=PENDING;");
    let action = TargetComparison::new(app, &Ctx::background(), &task(), &target, &source)
        .decide()
        .await;
    assert!(matches!(action, HeadOutcome::InSync { recorded: true }));
    let requests = wire.take_requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method(), Method::HEAD);
    assert_version_address(&requests[0]);
    assert_eq!(requests[0].headers()["x-amz-tagging-directive"], "ACCESS");
    assert_eq!(requests[0].headers()["x-s3lite-source-proxy-request"], "false");
}

#[tokio::test]
async fn a_missing_remote_version_needs_a_full_upload() {
    let (app, notices) = app_with_events();
    let (target, wire) = remote(vec![reply(
        StatusCode::NOT_FOUND,
        &[("x-s3lite-error-code", "NoSuchVersion")],
        "",
    )]);
    let action = TargetComparison::new(app, &Ctx::background(), &task(), &target, &source())
        .decide()
        .await;
    assert!(matches!(action, HeadOutcome::Apply(action) if action.0 == REPLICATE_ALL.0));
    let requests = wire.take_requests();
    assert_eq!(requests.len(), 1);
    assert_version_address(&requests[0]);
    assert!(notices.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn access_denied_defers_replication_and_reports_the_source_version() {
    let (app, notices) = app_with_events();
    let (target, wire) = remote(vec![reply(
        StatusCode::FORBIDDEN,
        &[("x-s3lite-error-code", "AccessDenied")],
        "",
    )]);
    let action = TargetComparison::new(app, &Ctx::background(), &task(), &target, &source())
        .decide()
        .await;
    let HeadOutcome::Rejected(error) = action else {
        panic!("a refused HEAD must defer the upload")
    };
    assert_eq!(s3c::to_error_response(&error).code, "AccessDenied");
    let requests = wire.take_requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method(), Method::HEAD);
    let events = notices.0.lock().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_name, event::OBJECT_REPLICATION_NOT_TRACKED);
    assert_eq!(events[0].bucket_name, "source-bucket");
    assert_eq!(events[0].object.version_id, VERSION);
}

#[tokio::test]
async fn metadata_replication_sends_source_headers_in_a_copy_of_the_same_replica_version() {
    let (app, _) = app_with_events();
    let result = "<CopyObjectResult><ETag>\"5d41402abc4b2a76b9719d911017c592\"</ETag><LastModified>2023-11-14T22:13:20Z</LastModified></CopyObjectResult>";
    let (target, wire) = remote(vec![replica_head(), reply(StatusCode::OK, &[], result)]);
    let mut source = source();
    source.user_tags = "state=published".into();
    source.user_defined.insert("x-amz-meta-owner".into(), "reports".into());
    let task = task();
    let ctx = Ctx::background();
    let action = TargetComparison::new(app, &ctx, &task, &target, &source).decide().await;
    assert!(matches!(action, HeadOutcome::Apply(action) if action.0 == REPLICATE_METADATA.0));

    MetadataCopy::new(&ctx, &task, &target, &source).run().await.unwrap();
    let requests = wire.take_requests();
    assert_eq!(requests.len(), 2);
    let copied = &requests[1];
    assert_eq!(copied.method(), Method::PUT);
    assert_eq!(copied.uri().path(), TARGET_PATH);
    assert_eq!(
        copied.headers()["x-amz-copy-source"],
        format!("replica-bucket/{OBJECT}?versionId={VERSION}")
    );
    assert_eq!(copied.headers()["x-s3lite-source-replication-request"], "true");
    assert_eq!(copied.headers()["x-amz-meta-owner"], "reports");
    assert_eq!(copied.headers()["x-amz-tagging"], "state=published");
    assert_eq!(copied.headers()["x-amz-metadata-directive"], "REPLACE");
    assert!(copied.body().is_empty());
}

/// A resync of an existing object leaves a null version alone when the replica reports a newer
/// version: nothing is copied at the replica and the source records that the target does not track it.
#[tokio::test]
async fn a_null_version_the_resync_leaves_alone_is_reported_and_never_copied() {
    let (app, notices) = app_with_events();
    let (target, wire) = remote(vec![reply(
        StatusCode::OK,
        &[
            ("last-modified", "Tue, 14 Nov 2023 22:13:20 GMT"),
            ("etag", "\"5d41402abc4b2a76b9719d911017c592\""),
            ("content-type", "text/csv"),
            ("content-length", "5"),
            ("x-amz-version-id", "null"),
        ],
        "",
    )]);
    let mut source = source();
    source.version_id = NULL_VERSION_ID.into();
    source.mod_time = Timestamp::from_secs_nanos(1_700_000_500, 0);
    let task = ReplicateObjectInfo { op_type: replication::EXISTING_OBJECT_REPLICATION_TYPE, ..task() };
    let action = TargetComparison::new(app, &Ctx::background(), &task, &target, &source).decide().await;
    assert!(matches!(action, HeadOutcome::InSync { recorded: true }), "the resync copies nothing at the replica and still records the target");
    let requests = wire.take_requests();
    assert_eq!(requests.len(), 1, "the null version is only asked about, never uploaded");
    assert_eq!(requests[0].method(), Method::HEAD);
    assert_eq!(requests[0].uri().path(), TARGET_PATH);
    assert_eq!(requests[0].uri().query().unwrap(), "versionId=null");
    let events = notices.0.lock().unwrap();
    assert_eq!(events.len(), 1, "the version the resync leaves alone is reported once");
    assert_eq!(events[0].event_name, event::OBJECT_REPLICATION_NOT_TRACKED);
    assert_eq!(events[0].object.version_id, NULL_VERSION_ID);
}

#[tokio::test]
async fn a_resync_of_a_version_the_replica_already_holds_completes_the_source_status() {
    let (app, notices) = app_with_events();
    let (target, wire) = remote(vec![replica_head()]);
    let task = ReplicateObjectInfo { op_type: replication::EXISTING_OBJECT_REPLICATION_TYPE, ..task() };
    let action = TargetComparison::new(app, &Ctx::background(), &task, &target, &source()).decide().await;
    assert!(matches!(action, HeadOutcome::InSync { recorded: true }), "a resync that finds the version at the replica records it as done");
    assert_eq!(wire.take_requests().len(), 1, "a replica that already matches is not uploaded to again");
    assert!(notices.0.lock().unwrap().is_empty(), "a version the replica holds is not reported as untracked");
}

#[tokio::test]
async fn a_replica_that_matches_turns_a_failed_source_status_into_a_completed_one() {
    let (app, notices) = app_with_events();
    let (target, wire) = remote(vec![replica_head()]);
    let mut source = source();
    source.replication_status_internal = format!("{ARN}=FAILED;");
    let action = TargetComparison::new(app, &Ctx::background(), &task(), &target, &source).decide().await;
    assert!(matches!(action, HeadOutcome::InSync { recorded: true }), "the replica holds the version, so the source records it as completed although its status says failed");
    assert_eq!(wire.take_requests().len(), 1, "the version is not copied a second time");
    assert!(notices.0.lock().unwrap().is_empty(), "a version the replica holds is not reported as untracked");
}

/// The sender holds no customer key, so the replica refuses the head of an SSE-C version. Only a
/// full retransmit can complete: a metadata-only copy would fail on the undecryptable checksum.
#[tokio::test]
async fn a_replica_that_refuses_an_encrypted_version_needs_a_full_upload() {
    let (app, notices) = app_with_events();
    let refused = ERROR_CODES.to_api_err(ERR_SSE_ENCRYPTED_OBJECT);
    let (target, wire) = planned(vec![Ok(
        Response::builder()
            .status(StatusCode::BAD_REQUEST)
            .header("x-s3lite-error-code", refused.code.as_str())
            .header("x-s3lite-error-desc", refused.description.as_str())
            .body(full_body(Bytes::new()))
            .unwrap(),
    )]);
    let mut source = source();
    source.user_defined.insert(crate::internal::crypto::META_SEALED_KEY_SSEC.into(), "sealed".into());
    let action = TargetComparison::new(app, &Ctx::background(), &task(), &target, &source).decide().await;
    assert!(matches!(action, HeadOutcome::Apply(action) if action.0 == REPLICATE_ALL.0), "a replica that cannot read an SSE-C version is given the whole version");
    assert_eq!(wire.take_requests().len(), 1, "the refusal of the head does not make the replica be asked again");
    assert!(notices.0.lock().unwrap().is_empty(), "a version that is about to be copied is not reported as untracked");
}

/// A replica that refuses the head of a version outright (a versioned request it does not serve)
/// still takes the version in full.
#[tokio::test]
async fn a_replica_that_refuses_the_head_of_a_version_needs_a_full_upload() {
    let (app, notices) = app_with_events();
    let (target, wire) = remote(vec![reply(StatusCode::METHOD_NOT_ALLOWED, &[("x-s3lite-error-code", "MethodNotAllowed")], "")]);
    let action = TargetComparison::new(app, &Ctx::background(), &task(), &target, &source()).decide().await;
    assert!(matches!(action, HeadOutcome::Apply(action) if action.0 == REPLICATE_ALL.0), "a target that refuses a versioned head takes the whole version");
    let requests = wire.take_requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method(), Method::HEAD);
    assert!(notices.0.lock().unwrap().is_empty(), "a version that is about to be copied is not reported as untracked");
}
