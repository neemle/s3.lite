use super::{Ctx, ErasureObjects, StorageError, admin_types, error_equals, stat_all_dirs};

#[tokio::test]
async fn an_unavailable_drive_is_offline_in_a_directory_heal_report() {
    let outcomes = stat_all_dirs(&Ctx::background(), &[None], "reports", "archive").await;
    let report = ErasureObjects::dir_drive_info(&outcomes[0], "/drives/reports-01".into());

    assert_eq!(report.state, admin_types::DRIVE_STATE_OFFLINE);
    assert!(error_equals(&outcomes[0], &StorageError::DiskNotFound));
}
