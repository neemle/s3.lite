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
