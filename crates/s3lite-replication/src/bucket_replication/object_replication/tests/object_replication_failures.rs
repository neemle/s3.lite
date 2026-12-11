use super::*;

#[tokio::test]
async fn a_name_held_by_another_operation_is_queued_for_another_round() {
    let node = node_with(Vec::new());
    node.store("");
    let ctx = Ctx::background().child();
    ctx.cancel();

    let infos = ObjectReplication { app: node.app, ctx, object_api: node.objects.clone() as Arc<dyn ObjectLayer>, info: node.task(), status: replication::StatusType::default() }.run().await;

    assert!(infos.targets.is_empty(), "the version is not replicated while another operation holds its name");
    assert!(node.wire.take_requests().is_empty(), "nothing is sent to the replica");
    let entry = node.queued_again().await.expect("the version waits for another round instead of being dropped");
    assert_eq!((entry.bucket.as_str(), entry.object.as_str(), entry.version_id.as_str()), (BUCKET, OBJECT, VERSION), "the whole version is saved for the retry");
    assert_eq!(node.events(), [event::OBJECT_REPLICATION_NOT_TRACKED], "and the round that gave up says so");
}

#[tokio::test]
async fn a_target_this_node_has_no_client_for_is_reported_missing() {
    let node = node_at(vec![Ok(accepted())], BucketConfigs::with_replication(BUCKET, config_to(&[ARN, OTHER])), "");
    node.store("");

    let infos = replicate(&node, node.task()).await;

    assert_eq!(infos.targets.len(), 1, "only the target this node can reach was tried");
    assert_eq!(infos.replication_status(), *replication::COMPLETED, "the version that could be sent was sent");
    let events = node.events();
    assert_eq!(events.len(), 2);
    assert!(events.contains(&event::OBJECT_REPLICATION_NOT_TRACKED), "the target without a client is reported");
    assert!(events.contains(&event::OBJECT_REPLICATION_COMPLETE), "and the version that reached the other target is reported");
}

#[tokio::test]
async fn a_target_that_refuses_the_version_is_queued_for_another_round() {
    let node = node_with(vec![Ok(refused())]);
    node.store("");

    let infos = replicate(&node, node.task()).await;

    assert_eq!(infos.replication_status(), *replication::FAILED, "the replica refused the version");
    assert_eq!(node.metadata_writes(), vec![(BUCKET.to_string(), OBJECT.to_string())], "the failure is recorded at the source");
    assert_eq!(node.metadata_of().get(xhttp::AMZ_BUCKET_REPLICATION_STATUS).map(String::as_str), Some("FAILED"), "so a client reading the object sees that it is not replicated");
    let entry = node.queued_again().await.expect("the version is tried again later");
    assert_eq!((entry.bucket.as_str(), entry.object.as_str(), entry.version_id.as_str()), (BUCKET, OBJECT, VERSION));
    assert_eq!(entry.retry_count, 1, "the retry count keeps the queue from flooding while the target is down");
    assert_eq!(node.events(), [event::OBJECT_REPLICATION_FAILED]);
}

#[tokio::test]
async fn a_source_status_that_cannot_be_written_is_tried_again_and_then_queued() {
    let node = node_with(vec![Ok(accepted())]);
    node.store("");
    node.objects.refused_metadata.lock().unwrap().insert(OBJECT.into());

    let infos = replicate(&node, node.task()).await;

    assert_eq!(infos.replication_status(), *replication::COMPLETED, "the version itself did reach the replica");
    assert_eq!(node.metadata_writes().len(), 3, "the record of the outcome is tried three times before the node gives up");
    assert!(node.metadata_of().is_empty(), "a status that was never written leaves the stored object as it was");
    let entry = node.queued_again().await.expect("the version goes to the failed list so the retry does not wait for the scanner");
    assert_eq!((entry.bucket.as_str(), entry.object.as_str(), entry.version_id.as_str()), (BUCKET, OBJECT, VERSION), "the version whose status is missing is the one that is queued");
    assert_eq!(node.events(), [event::OBJECT_REPLICATION_COMPLETE], "the event still names the version as replicated, since the data is on the target");
}
