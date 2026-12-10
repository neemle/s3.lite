use super::*;

/// The decision the DELETE handler queued when its rule leaves `arn` out of replicating the delete.
fn decision_excluding(arn: &str) -> String {
    format!("{arn}=false;false;{arn};reports,")
}

#[tokio::test]
async fn a_target_the_queued_decision_leaves_out_of_the_delete_is_never_asked() {
    let node = replicated_node(Vec::new());
    node.objects.store(ObjectInfo { bucket: BUCKET.into(), name: OBJECT.into(), version_id: VERSION.into(), delete_marker: true, ..Default::default() }, b"");

    let infos = DeleteReplication::new(node.app, &Ctx::background(), marker(&decision_excluding(ARN)), node.objects.clone() as Arc<dyn ObjectLayer>).replicate().await;
    assert!(infos.targets.is_empty(), "the delete was queued with this target told not to replicate it");
    assert!(node.wire.take_requests().is_empty(), "so the replica is not even contacted");
    assert_eq!(*node.objects.deletes.lock().unwrap(), vec![(BUCKET.to_string(), OBJECT.to_string(), VERSION.to_string())], "the source still records its own delete");
    assert_eq!(node.events(), [event::OBJECT_REPLICATION_COMPLETE], "and the delete is reported, with nothing to send");
}

#[tokio::test]
async fn a_replicated_delete_whose_source_version_is_gone_still_names_the_marker_it_replicated() {
    let node = replicated_node(vec![Ok(replica_head()), Ok(reply(StatusCode::NO_CONTENT, &[], ""))]);
    node.objects.store(ObjectInfo { bucket: BUCKET.into(), name: OBJECT.into(), version_id: VERSION.into(), delete_marker: true, ..Default::default() }, b"");
    node.objects.gone_deletes.lock().unwrap().insert(OBJECT.into());

    let infos = DeleteReplication::new(node.app, &Ctx::background(), marker(&decision(ARN)), node.objects.clone() as Arc<dyn ObjectLayer>).replicate().await;
    assert_eq!(infos.replication_status(), *replication::COMPLETED, "the replica did delete the marker it held");
    let events = node.notices.0.lock().unwrap().clone();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_name, event::OBJECT_REPLICATION_COMPLETE, "the delete of the replica is still an event for the bucket");
    assert_eq!(events[0].object.name, OBJECT, "the replica took the delete, so the notification names the marker the delete carried");
    assert_eq!(events[0].object.version_id, VERSION, "and the marker version the delete names, even though this node no longer holds it");
    assert!(events[0].object.delete_marker, "the event is about the delete marker the source was to write");
}

/// The delete of an object that has no version of its own: what the DELETE handler of a bucket that is
/// not versioned queues (crates/s3lite-s3-api/src/delete.rs:229 puts the version of the object into one
/// of the two fields, so an object with no version leaves both empty).
fn unversioned_delete() -> DeletedObjectReplicationInfo {
    DeletedObjectReplicationInfo {
        bucket: BUCKET.into(),
        op_type: replication::OBJECT_REPLICATION_TYPE,
        deleted_object: DeletedObject {
            object_name: OBJECT.into(),
            replication_state: ReplicationState { replicate_decision_str: decision(ARN), ..Default::default() },
            ..Default::default()
        },
        ..Default::default()
    }
}

#[tokio::test]
async fn a_delete_that_names_no_version_is_sent_without_any_probe_of_a_marker() {
    let node = replicated_node(vec![Ok(reply(StatusCode::NO_CONTENT, &[], ""))]);
    node.objects.store(ObjectInfo { bucket: BUCKET.into(), name: OBJECT.into(), ..Default::default() }, b"");

    let infos = DeleteReplication::new(node.app, &Ctx::background(), unversioned_delete(), node.objects.clone() as Arc<dyn ObjectLayer>).replicate().await;
    assert_eq!(infos.replication_status(), *replication::COMPLETED, "the replica dropped the object the delete names");
    assert!(node.objects.lookups.lock().unwrap().is_empty(), "a delete with no marker version has no creation to re-check at the source");

    let requests = node.wire.take_requests();
    assert_eq!(requests.len(), 1, "the replica is asked once, to drop the object, and never about a marker");
    assert_eq!(requests[0].method(), http::Method::DELETE);
    assert!(!requests[0].uri().query().unwrap_or_default().contains("versionId"), "the delete names no version, so none goes into the request");
    assert_eq!(*node.objects.deletes.lock().unwrap(), vec![(BUCKET.to_string(), OBJECT.to_string(), String::new())], "the source records its own delete of the versionless object");
    assert_eq!(node.events(), [event::OBJECT_REPLICATION_COMPLETE], "and the bucket is told the delete is replicated");
}
