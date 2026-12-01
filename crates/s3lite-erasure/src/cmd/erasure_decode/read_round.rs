use s3lite_types::cmd::storage_errors::StorageError;
use crate::prelude::Error;

// The state of one `parallelReader::Read`: the blocks read so far and the failures seen.
pub(super) struct ReadRound {
    pub(super) new_buf: Vec<Vec<u8>>,
    pub(super) disks_not_found: i32,
    pub(super) bitrot_heal: bool,
    pub(super) missing_parts_heal: bool,
}

impl ReadRound {
// Records what a failed read says about the drive: a part to heal, a bitrot to heal or a drive that is gone.
    pub(super) fn note_read_error(&mut self, err: &Error) {
        if s3lite_errkit::has(err, &StorageError::FileNotFound) {
            self.missing_parts_heal = true;
        } else if s3lite_errkit::has(err, &StorageError::FileCorrupt)
            || s3lite_errkit::is_unexpected_eof(err)
        {
            self.bitrot_heal = true;
        } else if s3lite_errkit::has(err, &StorageError::DiskNotFound) {
            self.disks_not_found += 1;
        }
    }
}
