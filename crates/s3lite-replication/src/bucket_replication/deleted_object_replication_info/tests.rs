use super::*;

#[test]
fn a_delete_is_a_purge_when_it_names_a_version_and_a_marker_creation_when_it_names_none() {
    let mut deletion = DeletedObjectReplicationInfo::default();
    assert!(!deletion.is_version_purge(), "neither a version nor a marker is named");
    deletion.deleted_object.delete_marker_version_id = "marker".to_string();
    assert!(!deletion.is_version_purge(), "a marker without a purge status is a creation");
    assert_eq!(deletion.version_id(), "marker");
    deletion.deleted_object.version_id = "version".to_string();
    assert!(deletion.is_version_purge());
    assert_eq!(deletion.version_id(), "marker", "the marker wins when both are named");
}

#[test]
fn the_object_a_delete_is_announced_about_is_the_marker_the_delete_created() {
    let mut deletion = DeletedObjectReplicationInfo {
        bucket: "bucket".into(),
        deleted_object: DeletedObject { object_name: "year/report.csv".into(), delete_marker: true, delete_marker_version_id: "marker".into(), ..Default::default() },
        ..Default::default()
    };

    let marker = deletion.marker_info();
    assert_eq!(marker.bucket, "bucket");
    assert_eq!(marker.name, "year/report.csv");
    assert_eq!(marker.version_id, "marker", "the notification names the version the delete created");
    assert!(marker.delete_marker);

    deletion.deleted_object.delete_marker_version_id = String::new();
    deletion.deleted_object.version_id = "purged".into();
    assert_eq!(deletion.marker_info().version_id, "purged", "a purge names the version it removed");
}

#[test]
fn an_mrf_entry_of_a_delete_carries_the_marker_version_and_no_bytes() {
    let deletion = DeletedObjectReplicationInfo {
        bucket: "bucket".into(),
        deleted_object: DeletedObject { object_name: "year/report.csv".into(), version_id: "purged".into(), delete_marker_version_id: "marker".into(), ..Default::default() },
        retry_count: 2,
        ..Default::default()
    };

    let entry = deletion.to_mrf_entry();
    assert_eq!(entry.bucket, "bucket");
    assert_eq!(entry.object, "year/report.csv");
    assert_eq!(entry.version_id, "marker");
    assert_eq!(entry.retry_count, 2);
    assert_eq!(entry.sz, 0, "a delete has no payload to fetch again");

    let operation = &deletion as &dyn ReplicationWorkerOperation;
    assert_eq!(operation.to_mrf_entry().object, "year/report.csv", "the interface says what the type says");
    assert!(operation.as_any().downcast_ref::<DeletedObjectReplicationInfo>().is_some(), "the pool gets its concrete operation back");
    assert!(operation.as_any().downcast_ref::<ReplicateObjectInfo>().is_none(), "and it never guesses a put");
}
