use super::*;
use crate::bucket_replication::object_doubles_tests::with_replication_state;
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
    assert_eq!(request.headers()["x-s3lite-source-replication-request"], "true");
    assert!(!request.headers().contains_key("x-s3lite-source-deletemarker"));
}

#[tokio::test]
async fn resync_creates_a_missing_delete_marker_at_its_original_time_and_records_the_reset() {
    let (app, _) = app_with_events();
    let (mut target, wire) = remote(vec![
        reply(StatusCode::NOT_FOUND, &[("x-s3lite-error-code", "NoSuchVersion")], ""),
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
    assert_eq!(probe.headers()["x-s3lite-check-replication-ready"], "true");
    assert_eq!(probe.headers()["x-s3lite-source-proxy-request"], "false");
    assert_eq!(delete.headers()["x-s3lite-source-deletemarker"], "true");
    assert_eq!(delete.headers()["x-s3lite-source-mtime"], "2023-11-14T22:13:20Z");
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
        &[("x-s3lite-error-code", "AccessDenied")],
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

#[tokio::test]
async fn a_marker_the_source_already_replicated_is_not_sent_to_the_replica_again() {
    let (app, notices) = app_with_events();
    let (target, wire) = remote(Vec::new());
    let mut task = delete_marker();
    task.deleted_object.replication_state.targets = HashMap::from([(ARN.into(), replication::COMPLETED.clone())]);

    let result = TargetDeletion::new(app, &Ctx::background(), &task, &target).run().await;

    assert_eq!(result.replication_status, *replication::COMPLETED, "the source already recorded this marker as replicated at the replica");
    assert!(result.err.is_none(), "a delete that needs nothing is not a failure");
    assert!(wire.take_requests().is_empty(), "the replica is not asked about a marker it already has");
    assert!(notices.0.lock().unwrap().is_empty(), "nothing is reported for a delete that was not tried");
}

#[tokio::test]
async fn a_replica_marked_offline_is_not_asked_for_a_delete() {
    let (app, notices) = app_with_events();
    with_replication_state(app);
    let (target, wire) = remote(Vec::new());
    app.repl.bucket_target_sys.is_offline(&target.endpoint_url());
    tokio::task::yield_now().await;
    app.repl.bucket_target_sys.mark_offline(&target.endpoint_url());

    let result = TargetDeletion::new(app, &Ctx::background(), &delete_marker(), &target).run().await;

    assert_eq!(result.replication_status, *replication::FAILED, "a delete that cannot be sent is a failure for the target");
    assert!(result.err.is_some(), "and the reason is kept for the caller");
    assert!(wire.take_requests().is_empty(), "a replica this node holds for offline is never asked");
    assert_eq!(notices.0.lock().unwrap().iter().map(|args| args.event_name).collect::<Vec<_>>(), [event::OBJECT_REPLICATION_NOT_TRACKED], "the owner is told the delete is not tracked");
}

#[tokio::test]
async fn a_replica_that_is_ready_for_the_marker_gets_the_delete_after_all() {
    let (app, _) = app_with_events();
    let (target, wire) = remote(vec![
        reply(StatusCode::FORBIDDEN, &[("x-s3lite-error-code", "AccessDenied"), ("x-s3lite-replication-ready", "true")], ""),
        reply(StatusCode::NO_CONTENT, &[], ""),
    ]);

    let result = TargetDeletion::new(app, &Ctx::background(), &delete_marker(), &target).run().await;

    assert_eq!(result.replication_status, *replication::COMPLETED, "the replica says it is ready for the marker, so the refusal of the probe does not stop the delete");
    let requests = wire.take_requests();
    assert_eq!(requests.len(), 2, "the probe is answered with a refusal and the delete is sent all the same");
    assert_eq!(requests[0].method(), Method::HEAD);
    assert_eq!(requests[1].method(), Method::DELETE);
}

#[tokio::test]
async fn a_delete_that_names_no_marker_version_is_sent_as_it_is_and_records_no_reset_stamp() {
    let (app, _) = app_with_events();
    let (mut target, wire) = remote(vec![reply(StatusCode::NO_CONTENT, &[], "")]);
    target.reset_id = "reset-replica".into();
    let mut task = delete_marker();
    task.deleted_object.delete_marker_version_id.clear();

    let result = TargetDeletion::new(app, &Ctx::background(), &task, &target).run().await;

    assert_eq!(result.replication_status, *replication::COMPLETED);
    assert!(result.resync_timestamp.is_empty(), "a delete the rule queued on its own is not a resync, even at a replica in the middle of one");
    let requests = wire.take_requests();
    assert_eq!(requests.len(), 1, "a delete that names no marker version is not probed first: there is no marker for the replica to wait on");
    assert_eq!(requests[0].method(), Method::DELETE);
    assert_eq!(requests[0].uri().path(), TARGET_PATH);
    assert!(!requests[0].uri().query().unwrap_or_default().contains("versionId"), "nothing names a version, so the delete is addressed to the object itself");
    assert!(!requests[0].headers().contains_key("x-s3lite-source-deletemarker"), "with no marker version there is no marker creation to ask for");
}
