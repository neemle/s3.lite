use crate::ctx::Prepared;
use crate::doubles_tests::{
    ScriptMetadata, ScriptNotifier, ScriptPolicy, ScriptedObjects, request_with_metadata,
    request_with_notifier,
};
use crate::s3::Adapter;
use http::{HeaderMap, Method};
use s3lite_services::cmd::new_tier_config_mgr;
use s3lite_services::internal::bucket::{object::lock::Retention, versioning::Versioning};
use s3lite_services::internal::event;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
use s3s::S3;
use s3s::dto::DeleteObjectInput;
use std::sync::Arc;

#[tokio::test]
async fn deleting_the_current_object_in_a_suspended_bucket_reports_its_null_delete_marker() {
    let (request, objects, _) = request_with_metadata(
        "DeleteObject",
        ("records", "archive"),
        Method::DELETE,
        "/records/archive",
        HeaderMap::new(),
        DeleteObjectInput {
            bucket: "records".into(),
            key: "archive".into(),
            ..Default::default()
        },
        ScriptedObjects {
            written: ObjectInfo {
                bucket: "records".into(),
                name: "archive".into(),
                version_id: NULL_VERSION_ID.into(),
                delete_marker: true,
                ..Default::default()
            },
            ..Default::default()
        },
        ScriptPolicy::default(),
        ScriptMetadata {
            versioning: Some(Versioning {
                status: "Suspended".into(),
                ..Default::default()
            }),
            object_lock_retention: Some(Retention::default()),
            ..Default::default()
        },
    );
    let state = Prepared::of(&request.extensions).state;
    state
        .tiers
        .tier_config_mgr
        .svc_set(Some(Arc::new(new_tier_config_mgr(&state.repl, state.host_ports()))));

    let response = Adapter.delete_object(request).await.unwrap();

    assert_eq!(response.output.delete_marker, Some(true));
    assert_eq!(response.output.version_id.as_deref(), Some(NULL_VERSION_ID));
    assert_eq!(objects.asked(), ["delete_object records archive"]);
}

#[tokio::test]
async fn permanently_removing_a_delete_marker_announces_the_version_deletion() {
    const VERSION: &str = "c58f7ee6-c888-456a-b8fb-4869f402f985";
    let marker = ObjectInfo {
        bucket: "records".into(),
        name: "archive".into(),
        version_id: VERSION.into(),
        delete_marker: true,
        ..Default::default()
    };
    let uri = format!("/records/archive?versionId={VERSION}");
    let (request, objects, _, notifier) = request_with_notifier(
        "DeleteObject",
        ("records", "archive"),
        Method::DELETE,
        &uri,
        HeaderMap::new(),
        DeleteObjectInput {
            bucket: "records".into(),
            key: "archive".into(),
            version_id: Some(VERSION.into()),
            ..Default::default()
        },
        ScriptedObjects {
            object: Some(marker.clone()),
            written: marker,
            ..Default::default()
        },
        ScriptPolicy::default(),
        ScriptMetadata {
            versioning: Some(Versioning { status: "Enabled".into(), ..Default::default() }),
            object_lock_retention: Some(Retention::default()),
            ..Default::default()
        },
        ScriptNotifier::default(),
    );
    let state = Prepared::of(&request.extensions).state;
    state.tiers.tier_config_mgr.svc_set(Some(Arc::new(new_tier_config_mgr(&state.repl, state.host_ports()))));

    let response = Adapter.delete_object(request).await.unwrap();

    assert_eq!(response.output.delete_marker, Some(true));
    assert_eq!(response.output.version_id.as_deref(), Some(VERSION));
    assert_eq!(objects.asked(), ["delete_object records archive"]);
    assert_eq!(*notifier.calls.lock(), [format!("deliver_entry {}", event::OBJECT_REMOVED_DELETE)]);
}
