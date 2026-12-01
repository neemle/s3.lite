//! The drive state a listing reports for a failure that is not one of the known ones.
use crate::admin_types;
use crate::cmd::StorageError;
use crate::erasure::disk_info::disk_err_to_drive_state;

#[test]
fn an_unknown_drive_failure_keeps_the_cause_that_explains_it() {
    let error = anyhow::Error::new(StorageError::FileCorrupt);

    assert_eq!(disk_err_to_drive_state(Some(&error)), format!("{} (cause: {error})", admin_types::DRIVE_STATE_UNKNOWN));
}
