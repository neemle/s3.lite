use super::*;
use crate::{DeleteMarkerMTime, DeletedObject, ReplicationState};
use http::Method;
use s3lite_time::Timestamp;
use std::collections::HashMap;

fn delete_marker() -> DeletedObjectReplicationInfo {
    DeletedObjectReplicationInfo {
        bucket: "source-bucket".into(),
        op_type: replication::OBJECT_REPLICATION_TYPE,
        deleted_object: DeletedObject {
            object_name: OBJECT.into(),
            delete_marker_version_id: VERSION.into(),
            delete_marker: true,
            delete_marker_m_time: DeleteMarkerMTime {
                time: Some(Timestamp::from_secs_nanos(1_700_000_000, 0)),
            },
            ..Default::default()
        },
        ..Default::default()
    }
}

#[tokio::test]
async fn version_purge_sends_a_versioned_delete_and_records_only_purge_status() {
    let (app, _) = app_with_events();
    let (target, wire) = remote(vec![reply(StatusCode::NO_CONTENT, &[], "")]);
    let mut task = delete_marker();
    task.deleted_object.delete_marker_version_id.clear();
    task.deleted_object.delete_marker = false;
    task.deleted_object.version_id = VERSION.into();
    task.deleted_object.replication_state = ReplicationState {
        targets: HashMap::from([(ARN.into(), replication::COMPLETED.clone())]),
        purge_targets: HashMap::from([(ARN.into(), replication::VERSION_PURGE_PENDING.clone())]),
        ..Default::default()
    };

    let result = TargetDeletion::new(app, &Ctx::background(), &task, &target).run().await;
    assert_eq!(result.version_purge_status, *replication::VERSION_PURGE_COMPLETE);
    assert_eq!(result.prev_replication_status, *replication::COMPLETED);
    assert!(result.replication_status.empty());
    assert!(result.err.is_none());
    let requests = wire.take_requests();
    assert_eq!(requests.len(), 1);
    let request = &requests[0];
    assert_eq!(request.method(), Method::DELETE);
    assert_version_address(request);
    assert_eq!(request.headers()["x-amz-replication-status"], "REPLICA");
    assert_eq!(request.headers()["x-minio-source-replication-request"], "true");
    assert!(!request.headers().contains_key("x-minio-source-deletemarker"));
}

#[tokio::test]
async fn resync_creates_a_missing_delete_marker_at_its_original_time_and_records_the_reset() {
    let (app, _) = app_with_events();
    let (mut target, wire) = remote(vec![
        reply(StatusCode::NOT_FOUND, &[("x-minio-error-code", "NoSuchVersion")], ""),
        reply(StatusCode::NO_CONTENT, &[], ""),
    ]);
    target.reset_id = "reset-replica".into();
    let task = DeletedObjectReplicationInfo {
        op_type: replication::EXISTING_OBJECT_REPLICATION_TYPE,
        ..delete_marker()
    };
    let result = TargetDeletion::new(app, &Ctx::background(), &task, &target).run().await;
    assert_eq!(result.replication_status, *replication::COMPLETED);
    assert!(result.version_purge_status.empty());
    assert_eq!(result.resync_timestamp.split_once(';').unwrap().1, "reset-replica");
    let requests = wire.take_requests();
    assert_eq!(requests.len(), 2);
    let probe = &requests[0];
    let delete = &requests[1];
    assert_eq!(probe.method(), Method::HEAD);
    assert_eq!(delete.method(), Method::DELETE);
    assert_version_address(probe);
    assert_version_address(delete);
    assert_eq!(probe.headers()["x-minio-check-replication-ready"], "true");
    assert_eq!(probe.headers()["x-minio-source-proxy-request"], "false");
    assert_eq!(delete.headers()["x-minio-source-deletemarker"], "true");
    assert_eq!(delete.headers()["x-minio-source-mtime"], "2023-11-14T22:13:20Z");
}

#[tokio::test]
async fn an_existing_delete_marker_is_completed_without_a_second_delete() {
    let (app, _) = app_with_events();
    let (target, wire) = remote(vec![reply(
        StatusCode::METHOD_NOT_ALLOWED,
        &[("x-amz-delete-marker", "true"), ("x-amz-version-id", VERSION)],
        "",
    )]);
    let result = TargetDeletion::new(app, &Ctx::background(), &delete_marker(), &target)
        .run()
        .await;
    assert_eq!(result.replication_status, *replication::COMPLETED);
    assert!(result.err.is_none());
    let requests = wire.take_requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method(), Method::HEAD);
    assert_version_address(&requests[0]);
}

#[tokio::test]
async fn a_destination_refusal_without_readiness_preserves_the_probe_error() {
    let (app, _) = app_with_events();
    let (target, wire) = remote(vec![reply(
        StatusCode::FORBIDDEN,
        &[("x-minio-error-code", "AccessDenied")],
        "",
    )]);
    let result = TargetDeletion::new(app, &Ctx::background(), &delete_marker(), &target)
        .run()
        .await;
    assert_eq!(result.replication_status, *replication::FAILED);
    assert_eq!(
        s3c::to_error_response(result.err.as_deref().unwrap()).code,
        "AccessDenied"
    );
    let requests = wire.take_requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method(), Method::HEAD);
}

#[tokio::test]
async fn a_refused_version_purge_records_a_failed_purge_without_a_creation_status() {
    let (app, _) = app_with_events();
    let (target, wire) = remote(vec![reply(
        StatusCode::FORBIDDEN,
        &[],
        "<Error><Code>AccessDenied</Code><Message>Cannot delete this version</Message></Error>",
    )]);
    let mut task = delete_marker();
    task.deleted_object.delete_marker = false;
    task.deleted_object.delete_marker_version_id.clear();
    task.deleted_object.version_id = VERSION.into();
    let result = TargetDeletion::new(app, &Ctx::background(), &task, &target).run().await;
    assert_eq!(result.version_purge_status, *replication::VERSION_PURGE_FAILED);
    assert!(result.replication_status.empty());
    assert_eq!(
        s3c::to_error_response(result.err.as_deref().unwrap()).code,
        "AccessDenied"
    );
    let requests = wire.take_requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method(), Method::DELETE);
    assert_version_address(&requests[0]);
}
