use super::*;
use crate::{ObjectInfo, ReplicateObjectInfo};
use http::Method;
use s3lite_time::Timestamp;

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
    assert_eq!(requests[0].headers()["x-minio-source-proxy-request"], "false");
}

#[tokio::test]
async fn a_missing_remote_version_needs_a_full_upload() {
    let (app, notices) = app_with_events();
    let (target, wire) = remote(vec![reply(
        StatusCode::NOT_FOUND,
        &[("x-minio-error-code", "NoSuchVersion")],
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
        &[("x-minio-error-code", "AccessDenied")],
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
    assert_eq!(copied.headers()["x-minio-source-replication-request"], "true");
    assert_eq!(copied.headers()["x-amz-meta-owner"], "reports");
    assert_eq!(copied.headers()["x-amz-tagging"], "state=published");
    assert_eq!(copied.headers()["x-amz-metadata-directive"], "REPLACE");
    assert!(copied.body().is_empty());
}
