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
use crate::cmd::erasure_decode::read_outcome::ReadOutcome;

// One finished read: the reader, its buffer and what came of the read.
pub(super) struct FinishedRead {
    pub(super) index: usize,
    pub(super) buf_idx: usize,
    pub(super) buffer: Vec<u8>,
    pub(super) outcome: ReadOutcome,
}
