use crate::cfg_common::to_xml;
use crate::cfg_digest::RawBody;
use crate::ctx::Prepared;
use crate::doubles_tests::{
    ScriptMetadata, ScriptNotifier, ScriptPolicy, ScriptedObjects, headers, request_with_notifier,
};
use crate::s3::Adapter;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use bytes::Bytes;
use http::Method;
use md5::{Digest, Md5};
use s3lite_services::cmd::new_tier_config_mgr;
use s3lite_services::internal::bucket::{object::lock::Retention, versioning::Versioning};
use s3lite_services::internal::event;
use s3lite_types::cmd::ObjectInfo;
use s3s::S3;
use s3s::dto::{Delete, DeleteObjectsInput, ObjectIdentifier};
use std::sync::Arc;

#[test]
fn replication_queue_keeps_pending_deletes_and_the_storage_version_of_a_directory() {
    use super::{DeletedObject, NULL_VERSION_ID, REPLICATE_INCOMING_DELETE, replication, replication_delete};

    let mut marker = DeletedObject { object_name: "report.csv".into(), delete_marker: true, ..Default::default() };
    marker.replication_state.replication_status_internal = replication::PENDING.to_string();
    let queued = replication_delete("records", &marker).unwrap();
    assert_eq!(queued.bucket, "records");
    assert_eq!(queued.event_type, REPLICATE_INCOMING_DELETE);
    assert!(queued.deleted_object.delete_marker);

    marker.replication_state.replication_status_internal = replication::COMPLETED.to_string();
    assert!(replication_delete("records", &marker).is_none());

    let mut directory = DeletedObject { object_name: "reports/".into(), ..Default::default() };
    directory.replication_state.version_purge_status_internal = replication::VERSION_PURGE_PENDING.0.clone();
    let pending = replication_delete("records", &directory).unwrap();
    assert_eq!(pending.deleted_object.version_id, NULL_VERSION_ID);
    assert_eq!(pending.deleted_object.version_purge_status(), *replication::VERSION_PURGE_PENDING);
    assert!(directory.version_id.is_empty(), "the client response retains its omitted version");

    directory.version_id = NULL_VERSION_ID.into();
    assert_eq!(replication_delete("records", &directory).unwrap().deleted_object.version_id, NULL_VERSION_ID);
}

#[tokio::test]
async fn delete_objects_reports_the_removed_marker_and_emits_a_delete_event() {
    const BUCKET: &str = "records";
    const KEY: &str = "archive";
    const VERSION: &str = "c58f7ee6-c888-456a-b8fb-4869f402f985";
    let delete = Delete {
        objects: vec![ObjectIdentifier { key: KEY.into(), version_id: Some(VERSION.into()), ..Default::default() }],
        quiet: Some(false),
    };
    let document = to_xml(&delete);
    let digest = STANDARD.encode(Md5::digest(&document));
    let input = DeleteObjectsInput::builder().bucket(BUCKET.into()).delete(delete).build().unwrap();
    let marker = ObjectInfo {
        bucket: BUCKET.into(),
        name: KEY.into(),
        version_id: VERSION.into(),
        delete_marker: true,
        ..Default::default()
    };
    let (mut request, objects, _, notifier) = request_with_notifier(
        "DeleteObjects",
        (BUCKET, ""),
        Method::POST,
        "/records?delete",
        headers(&[("content-md5", &digest), ("content-length", &document.len().to_string())]),
        input,
        ScriptedObjects { object: Some(marker.clone()), written: marker, ..Default::default() },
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
    request.extensions.insert(RawBody(Bytes::from(document)));

    let output = Adapter.delete_objects(request).await.unwrap().output;

    assert!(output.errors.is_none());
    let entries = output.deleted.unwrap();
    let [deleted] = entries.as_slice() else { panic!("expected one deleted object") };
    assert_eq!(deleted.key.as_deref(), Some(KEY));
    assert_eq!(deleted.version_id.as_deref(), Some(VERSION));
    assert_eq!(deleted.delete_marker, Some(true));
    assert_eq!(deleted.delete_marker_version_id.as_deref(), Some(VERSION));
    assert_eq!(objects.asked(), ["delete_object records archive"]);
    assert_eq!(*notifier.calls.lock(), [format!("deliver_entry {}", event::OBJECT_REMOVED_DELETE)]);
}
