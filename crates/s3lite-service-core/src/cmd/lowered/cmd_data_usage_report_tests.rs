use super::*;
use crate::cmd::memory_objects_tests::MemoryObjects;
use crate::cmd::{AppState, new_bucket_metadata};

#[tokio::test]
async fn loading_cached_usage_propagates_a_drive_failure_when_the_backup_is_missing() {
    use s3lite_types::cmd::StorageError;
    let store = Arc::new(MemoryObjects::new("records"));
    store.failures_on_read.write().insert(DATA_USAGE_OBJ_NAME_PATH.into(), StorageError::FaultyDisk);
    let error = load_data_usage_from_backend(&CancellationToken::new(), store).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "{error}");
}

#[tokio::test]
async fn cached_usage_supports_legacy_bucket_sizes_and_current_bucket_reports() {
    let store = Arc::new(MemoryObjects::new("records"));
    let objects: Arc<dyn ObjectLayer> = store.clone();
    let token = CancellationToken::new();

    let empty = load_data_usage_from_backend(&token, objects.clone()).await.unwrap();
    assert!(empty.bucket_sizes.is_empty() && empty.buckets_usage.is_empty());

    store.set_document(
        DATA_USAGE_OBJ_NAME_PATH,
        br#"{"bucketsSizes":{"records":384}}"#.to_vec(),
    );
    let legacy = load_data_usage_from_backend(&token, objects.clone()).await.unwrap();
    assert_eq!(legacy.buckets_usage["records"].size, 384);
    assert!(legacy.replication_info.is_empty());

    store.set_document(
        DATA_USAGE_OBJ_NAME_PATH,
        br#"{"bucketsUsageInfo":{"records":{"size":768,"objectsCount":3}}}"#.to_vec(),
    );
    let latest = load_data_usage_from_backend(&token, objects.clone()).await.unwrap();
    assert_eq!(latest.bucket_sizes["records"], 768);
    assert_eq!(latest.buckets_usage["records"].objects_count, 3);

    store.set_document(DATA_USAGE_OBJ_NAME_PATH, br#"{"bucketsUsageInfo": "#.to_vec());
    let error = load_data_usage_from_backend(&token, objects).await.unwrap_err();
    assert!(
        error
            .downcast_ref::<serde_json::Error>()
            .is_some_and(serde_json::Error::is_eof)
    );
}

#[tokio::test]
async fn legacy_replication_counters_follow_the_role_from_persisted_bucket_metadata() {
    let app = AppState::new();
    let store = Arc::new(MemoryObjects::new("records"));
    let objects: Arc<dyn ObjectLayer> = store.clone();
    let ctx = Ctx::background();
    let mut metadata = new_bucket_metadata("records");
    let role = "arn:s3lite:replication::west:records-archive";
    metadata.replication_config_xml = format!(
        "<ReplicationConfiguration><Role>{role}</Role><Rule><ID>backup</ID><Status>Enabled</Status><Priority>1</Priority><Destination><Bucket>arn:aws:s3:::records-archive</Bucket></Destination></Rule></ReplicationConfiguration>"
    ).into_bytes();
    metadata.save(app.host_ports(), &ctx, &objects).await.unwrap();
    store.set_document(
        DATA_USAGE_OBJ_NAME_PATH,
        br#"{
        "bucketsUsageInfo": {
            "records": {
                "size": 80,
                "objectsReplicatedTotalSize": 20,
                "objectsPendingReplicationTotalSize": 30,
                "objectsPendingReplicationCount": 2,
                "objectsFailedReplicationTotalSize": 10,
                "objectsFailedReplicationCount": 1
            },
            "retired": {"size": 120, "objectsReplicatedTotalSize": 100}
        }
    }"#
        .to_vec(),
    );

    let usage = load_data_usage_from_backend(&CancellationToken::new(), objects.clone())
        .await
        .unwrap();
    assert_eq!(usage.replication_info.len(), 1);
    let copied = &usage.replication_info[role];
    assert_eq!(copied.replicated_size, 20);
    assert_eq!(
        (copied.replication_pending_count, copied.replication_pending_size),
        (2, 30)
    );
    assert_eq!(
        (copied.replication_failed_count, copied.replication_failed_size),
        (1, 10)
    );

    for (counter, value, expected) in [
        ("objectsFailedReplicationCount", 1, (1, 0, 0)),
        ("objectsFailedReplicationTotalSize", 10, (0, 10, 0)),
        ("objectsPendingReplicationCount", 2, (0, 0, 2)),
    ] {
        // Old snapshots omit counters whose values were zero.
        let report = serde_json::json!({"bucketsUsageInfo": {"records": { (counter): value }}});
        store.set_document(DATA_USAGE_OBJ_NAME_PATH, serde_json::to_vec(&report).unwrap());
        let usage = load_data_usage_from_backend(&CancellationToken::new(), objects.clone()).await.unwrap();
        let copied = &usage.replication_info[role];
        assert_eq!((copied.replication_failed_count, copied.replication_failed_size, copied.replication_pending_count), expected, "{counter}");
    }
}
