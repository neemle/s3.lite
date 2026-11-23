use crate::cmd::bitrot::ReadAt;
use crate::cmd::erasure_coding::Erasure;
use crate::cmd::erasure_encode::{MultiWriter, WrappedErr};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::domain::types::erasure_errors::ErasureError;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use futures::stream::{FuturesUnordered, StreamExt};
use crate::cmd::bitrot_streaming::ShardWriter;
use crate::cmd::erasure_utils::write_data_blocks;
use s3lite_kernel::domain::kernel::miscutil::ceil_frac;
use s3lite_types::domain::types::typed_errors::RequestError;
use s3lite_ctx::Ctx;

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
        } else if s3lite_errkit::has(err, &StorageError::FileCorrupt) {
            self.bitrot_heal = true;
        } else if s3lite_errkit::has(err, &StorageError::DiskNotFound) {
            self.disks_not_found += 1;
        }
    }
}
