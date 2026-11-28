use super::*;
use crate::scanner_objects_tests::ScannerObjects;
use crate::scanner_pools_tests::ScannerPools;

#[tokio::test]
async fn prefix_usage_is_empty_until_pools_are_available() {
    let app = AppState::new();
    let token = CancellationToken::new();
    assert!(load_prefix_usage_from_backend(&app.infra, &token, "bucket").await.unwrap().is_empty());

    let pools = Arc::new(ScannerPools::default());
    *app.infra.pools.write() = Some(pools.clone());
    let usage = load_prefix_usage_from_backend(&app.infra, &token, "bucket").await.unwrap();
    assert_eq!(usage, HashMap::from([("/bucket/photos".into(), 7654)]));
    assert_eq!(*pools.queries.lock().unwrap(), ["bucket"]);
}

#[tokio::test]
async fn usage_updates_keep_the_last_primary_and_periodically_write_a_backup() {
    let store = Arc::new(ScannerObjects::default());
    let backup = format!("{DATA_USAGE_OBJ_NAME_PATH}.bkp");
    let (updates, rx) = tokio::sync::mpsc::channel(12);
    for objects_total_count in 1..=12 {
        updates.send(DataUsageInfo { objects_total_count, ..Default::default() }).await.unwrap();
    }
    drop(updates);
    store_data_usage_in_backend(&CancellationToken::new(), store.clone(), rx).await;
    let docs = store.documents.lock().unwrap();
    let main: DataUsageInfo = serde_json::from_slice(&docs[DATA_USAGE_OBJ_NAME_PATH]).unwrap();
    let backup: DataUsageInfo = serde_json::from_slice(&docs[&backup]).unwrap();
    assert_eq!((main.objects_total_count, backup.objects_total_count), (12, 11));
}

#[tokio::test]
async fn unsuccessful_primary_writes_leave_the_periodic_backup_readable() {
    let store = Arc::new(ScannerObjects::default());
    store.bad_writes.lock().unwrap().insert(DATA_USAGE_OBJ_NAME_PATH.into());
    let (updates, rx) = tokio::sync::mpsc::channel(11);
    for objects_total_count in 1..=11 {
        updates.send(DataUsageInfo { objects_total_count, ..Default::default() }).await.unwrap();
    }
    drop(updates);
    store_data_usage_in_backend(&CancellationToken::new(), store.clone(), rx).await;
    let docs = store.documents.lock().unwrap();
    assert!(!docs.contains_key(DATA_USAGE_OBJ_NAME_PATH));
    let backup: DataUsageInfo = serde_json::from_slice(&docs[&format!("{DATA_USAGE_OBJ_NAME_PATH}.bkp")]).unwrap();
    assert_eq!(backup.objects_total_count, 11);
}
