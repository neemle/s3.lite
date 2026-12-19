use s3lite_types::cmd::{
CHECK_PART_DISK_NOT_FOUND, CHECK_PART_FILE_CORRUPT, CHECK_PART_FILE_NOT_FOUND,
CHECK_PART_SUCCESS, CHECK_PART_UNKNOWN, CHECK_PART_VOLUME_NOT_FOUND,
};
use s3lite_types::cmd::StorageError;
use s3lite_types::reloc::erasure::{HealthResult, HealthResultESHealth, conv_part_err_to_int};

#[test]
fn a_health_result_lists_the_sets() {
    let mut result = HealthResult::default();
    assert_eq!(result.string(), "");
    result.es_health = vec![
        HealthResultESHealth { pool_id: 0, set_id: 1, healthy: true, ..Default::default() },
        HealthResultESHealth { pool_id: 2, set_id: 3, healthy: false, ..Default::default() },
    ];
    // the separator follows every set but the first (as the reference does): the sets run together
    assert_eq!(result.string(), "(Pool: 0 Set: 1 Healthy: true)(Pool: 2 Set: 3 Healthy: false) | ");
}

#[test]
fn a_failed_part_check_is_told_to_the_caller_as_a_number() {
    assert_eq!(conv_part_err_to_int(None), CHECK_PART_SUCCESS);
    assert_eq!(conv_part_err_to_int(Some(&StorageError::FileNotFound.into())), CHECK_PART_FILE_NOT_FOUND);
    assert_eq!(conv_part_err_to_int(Some(&StorageError::FileVersionNotFound.into())), CHECK_PART_FILE_NOT_FOUND);
    assert_eq!(conv_part_err_to_int(Some(&StorageError::FileCorrupt.into())), CHECK_PART_FILE_CORRUPT);
    assert_eq!(conv_part_err_to_int(Some(&StorageError::VolumeNotFound.into())), CHECK_PART_VOLUME_NOT_FOUND);
    assert_eq!(conv_part_err_to_int(Some(&StorageError::DiskNotFound.into())), CHECK_PART_DISK_NOT_FOUND);
    assert_eq!(conv_part_err_to_int(Some(&anyhow::anyhow!("other"))), CHECK_PART_UNKNOWN);
    assert_eq!(conv_part_err_to_int(Some(&anyhow::Error::new(StorageError::FileCorrupt).context("wrapped"))), CHECK_PART_FILE_CORRUPT);
}
