use s3lite_admin_types as admin_types;

// The number of drives that are in the OK state.
pub(crate) fn count_ok_drives(drives: &[admin_types::HealDriveInfo]) -> i64 {
    drives.iter().filter(|drive| drive.state == admin_types::DRIVE_STATE_OK).count() as i64
}
