use super::*;
use crate::ctx::Prepared;
use crate::doubles_tests::{ScriptMetadata, ScriptPolicy, ScriptedObjects, headers, request_with_metadata, signed_peer_request};
use bytes::Bytes;
use http::{Method, StatusCode};
use s3lite_ctx::Ctx;
use s3lite_services::cmd::new_bucket_target_sys;
use s3lite_services::s3_client::signer::SignRequest;
use s3lite_types::cmd::BucketInfo;
use tower::ServiceExt as _;

#[tokio::test]
async fn deletion_preserves_a_target_that_a_concurrent_replication_configuration_uses() {
    use s3lite_services::admin_types::{BucketTarget, REPLICATION_SERVICE};
    use s3lite_services::internal::bucket::replication;
    use s3lite_types::reloc::api_errors::ERR_BUCKET_REMOTE_REMOVE_DISALLOWED;
    use s3s::S3 as _;
    use std::sync::Arc;

    const ARN: &str = "arn:s3lite:replication:us-east-1:records-peer:backup";
    let xml = format!("<ReplicationConfiguration><Role>{ARN}</Role><Rule><ID>backup</ID>
        <Status>Enabled</Status><Priority>1</Priority><Filter><Prefix/></Filter>
        <Destination><Bucket>{ARN}</Bucket></Destination></Rule></ReplicationConfiguration>");
    let config = replication::parse_config(&mut xml.as_bytes()).unwrap();
    let input = DeleteBucketReplicationInput { bucket: "records".into(), ..Default::default() };
    let (request, _, metadata) = request_with_metadata(
        "DeleteBucketReplication", ("records", ""), Method::DELETE, "/records?replication", headers(&[]), input,
        ScriptedObjects { bucket: Some(BucketInfo::default()), ..Default::default() },
        ScriptPolicy::default(), ScriptMetadata::default(),
    );
    let state = Prepared::of(&request.extensions).state;
    *metadata.after_replication_delete.lock() = Some(Box::new(move || {
        state.buckets.bucket_metadata_sys.svc_set(Some(Arc::new(ScriptMetadata {
            replication: Some(config), ..Default::default()
        })));
    }));
    let background = Ctx::background().child();
    background.cancel();
    let registry = new_bucket_target_sys(background, state);
    registry.targets_map.lock().insert("records".into(), vec![BucketTarget {
        arn: ARN.into(), source_bucket: "records".into(), target_bucket: "backup".into(),
        type_: REPLICATION_SERVICE, ..Default::default()
    }]);
    registry.arn_remotes_map.lock().entry(ARN.into()).or_default();
    state.repl.bucket_target_sys.svc_set(Some(registry.clone()));

    let error = crate::s3::Adapter.delete_bucket_replication(request).await.unwrap_err();

    assert_eq!(error.code(), crate::errors::from_code(ERR_BUCKET_REMOTE_REMOVE_DISALLOWED).code());
    assert_eq!(registry.targets_map.lock()["records"][0].arn, ARN);
    assert_eq!(*metadata.written.lock(), [("records".into(), BUCKET_REPLICATION_CONFIG.into(), Vec::new())]);
}

#[tokio::test]
async fn deleting_bucket_replication_of_a_bucket_without_a_target_entry_answers_target_not_found() {
    let (template, objects, metadata) = request_with_metadata(
        "DeleteBucketReplication", ("records", ""), Method::DELETE, "/records?replication", headers(&[]), (),
        ScriptedObjects { bucket: Some(BucketInfo { name: "records".into(), ..Default::default() }), ..Default::default() },
        ScriptPolicy::default(), ScriptMetadata::default(),
    );
    let state = Prepared::of(&template.extensions).state;
    let background = Ctx::background().child();
    background.cancel();
    state.repl.bucket_target_sys.svc_set(Some(new_bucket_target_sys(background, state)));
    let service = crate::stack::build(state, crate::front::service(state));

    for _ in 0..2 {
        let request = signed_peer_request(state, SignRequest {
            method: "DELETE".into(), host: "s3.example".into(), path: "/records".into(),
            query: vec![("replication".into(), String::new())], headers: Vec::new(),
        }, Bytes::new());
        let response = service.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
        assert_eq!(status, StatusCode::NOT_FOUND, "{}", String::from_utf8_lossy(&body));
        assert!(String::from_utf8_lossy(&body).contains("AdminRemoteTargetNotFoundError</Code>"), "{}", String::from_utf8_lossy(&body));
    }

    // the configuration is removed before the targets are asked for, and nothing else is written
    assert_eq!(objects.asked(), ["get_bucket_info records", "get_bucket_info records"]);
    let writes = metadata.written.lock();
    assert_eq!(writes.len(), 2);
    for write in writes.iter() {
        assert_eq!(*write, ("records".into(), BUCKET_REPLICATION_CONFIG.into(), Vec::new()));
    }
}

#[tokio::test]
async fn concurrent_deletes_succeed_when_one_has_already_removed_the_remote_target() {
    use s3lite_services::admin_types::BucketTarget;
    use std::sync::Arc;

    const ARN: &str = "arn:s3lite:replication:us-east-1:records-peer:backup";
    let (template, _, metadata) = request_with_metadata(
        "DeleteBucketReplication", ("records", ""), Method::DELETE, "/records?replication", headers(&[]), (),
        ScriptedObjects { bucket: Some(BucketInfo::default()), ..Default::default() },
        ScriptPolicy::default(),
        ScriptMetadata {
            replication_missing: true,
            replication_read_gate: Some(Arc::new(tokio::sync::Barrier::new(2))),
            ..Default::default()
        },
    );
    let state = Prepared::of(&template.extensions).state;
    let background = Ctx::background().child();
    background.cancel();
    state.repl.bucket_monitor.svc_set(Some(
        s3lite_kernel::internal::bucket::bandwidth::new_monitor(background.to_token(), 1),
    ));
    let targets = new_bucket_target_sys(background, state);
    targets.targets_map.lock().insert("records".into(), vec![BucketTarget {
        source_bucket: "records".into(),
        target_bucket: "backup".into(),
        arn: ARN.into(),
        ..Default::default()
    }]);
    state.repl.bucket_target_sys.svc_set(Some(targets.clone()));
    let service = crate::stack::build(state, crate::front::service(state));
    let signed_delete = || signed_peer_request(state, SignRequest {
        method: "DELETE".into(), host: "s3.example".into(), path: "/records".into(),
        query: vec![("replication".into(), String::new())], headers: Vec::new(),
    }, Bytes::new());

    let (first, second) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        tokio::join!(service.clone().oneshot(signed_delete()), service.oneshot(signed_delete()))
    }).await.expect("both deletes list the target before trying to remove it");

    for result in [first, second] {
        let response = result.unwrap();
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
        assert_eq!(status, StatusCode::NO_CONTENT, "{}", String::from_utf8_lossy(&body));
    }
    assert!(targets.targets_map.lock()["records"].is_empty());
    let writes = metadata.written.lock();
    for configuration in [BUCKET_REPLICATION_CONFIG, BUCKET_TARGETS_FILE] {
        assert_eq!(writes.iter().filter(|(_, name, bytes)| name == configuration && bytes.is_empty()).count(), 2);
    }
}
