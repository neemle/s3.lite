use super::*;
use std::time::Duration;

#[test]
fn callers_get_separate_timeouts_for_listing_object_operations_and_shared_locks() {
    let infra = InfraState::new();
    assert_eq!(infra.listing_operation_timeout.timeout(), Duration::from_secs(5));
    assert_eq!(infra.operation_timeout.timeout(), Duration::from_secs(600));
    assert_eq!(infra.delete_operation_timeout.timeout(), Duration::from_secs(300));
    assert_eq!(infra.shared_lock_timeout.timeout(), Duration::from_secs(30));
    assert_eq!(infra.shared_lock_timeout.retry_interval(), Duration::from_secs(60));

    infra.listing_operation_timeout.log_failure();
    assert_eq!(
        infra
            .listing_operation_timeout
            .entries
            .load(std::sync::atomic::Ordering::SeqCst),
        1
    );
    assert_eq!(
        infra
            .operation_timeout
            .entries
            .load(std::sync::atomic::Ordering::SeqCst),
        0
    );
    assert_eq!(
        infra
            .delete_operation_timeout
            .entries
            .load(std::sync::atomic::Ordering::SeqCst),
        0
    );
}

#[test]
fn the_infrastructure_has_no_internode_interface_override_or_registered_drives_before_boot() {
    let infra = InfraState::new();
    assert!(infra.internode_interface.read().is_empty());
    assert!(get_storage_via_endpoint(&infra.drives, &Endpoint::default()).is_none());
    assert!(pool_layer(&infra).is_none());
}

#[tokio::test]
async fn stale_upload_cleanup_can_be_woken_after_the_interval_changes() {
    let infra = InfraState::new();
    let (tx, rx) = &*infra.stale_uploads_cleanup_interval_changed_ch;
    tx.try_send(()).unwrap();
    assert!(rx.lock().await.try_recv().is_ok());
}
