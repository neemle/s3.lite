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

// The byte range [offset, offset+length) of an object that a Decode serves.
#[derive(Clone, Copy)]
pub struct DecodeRange {
    pub offset: i64,
    pub length: i64,
}

impl DecodeRange {
// The blocks the range touches.
    pub(super) fn blocks(&self, block_size: i64) -> std::ops::RangeInclusive<i64> {
        self.offset / block_size..=(self.offset + self.length) / block_size
    }

// The part of block `block` the range covers: (offset in the block, length).
    pub(super) fn block_span(&self, block_size: i64, block: i64) -> (i64, i64) {
        let (start_block, end_block) = self.blocks(block_size).into_inner();
        if start_block == end_block {
            (self.offset % block_size, self.length)
        } else if block == start_block {
            let block_offset = self.offset % block_size;
            (block_offset, block_size - block_offset)
        } else if block == end_block {
            (0, (self.offset + self.length) % block_size)
        } else {
            (0, block_size)
        }
    }
}
