use super::*;
use crate::bucket_replication::deleted_object_replication_info::DeletedObjectReplicationInfo;

#[test]
fn an_mrf_entry_of_a_replicated_version_names_the_version_and_carries_its_size_and_retries() {
    let version = ReplicateObjectInfo {
        bucket: "source".into(),
        name: "year/report.csv".into(),
        version_id: "v1".into(),
        size: 42,
        retry_count: 3,
        ..Default::default()
    };
    let entry = version.to_mrf_entry();
    assert_eq!(entry.bucket, "source");
    assert_eq!(entry.object, "year/report.csv");
    assert_eq!(entry.version_id, "v1");
    assert_eq!(entry.sz, 42, "the size a retry has to fetch");
    assert_eq!(entry.retry_count, 3);

    let operation = &version as &dyn ReplicationWorkerOperation;
    assert_eq!(operation.to_mrf_entry().version_id, "v1", "the interface says what the type says");
    assert!(operation.as_any().downcast_ref::<ReplicateObjectInfo>().is_some(), "the pool gets its concrete operation back");
    assert!(operation.as_any().downcast_ref::<DeletedObjectReplicationInfo>().is_none(), "and it never guesses another operation");
}