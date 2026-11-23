//! Fixtures: a test host (one per test binary, handed to every drive) and drives on unique temporary directories.

#![allow(dead_code, unused_imports)]

mod test_env;
mod constants;
mod open_drive;
mod drive;
mod drive_position;

pub use test_env::TestEnv;
pub use constants::{BUCKET, TEST_ENV};
pub use open_drive::{
    bucket_drive, ctx, endpoint, env, format_json, get_version, host, is_storage_err,
    object_version, open_at, open_at_on, open_drive, open_drive_on, open_formatted,
    open_formatted_on, put_version, rename_in, stage_data, staged_move, sys,
};
pub use drive::Drive;
pub use drive_position::DrivePosition;
pub use s3lite_ports::ports::storage::StorageAPI;
