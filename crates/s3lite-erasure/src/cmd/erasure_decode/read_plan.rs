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

// What a read of the shards needs to know besides the readers: the size of the whole object and which readers to try
// first (`prefer` is empty or has one entry per reader).
#[derive(Clone, Copy)]
pub struct ReadPlan<'a> {
    pub total_length: i64,
    pub prefer: &'a [bool],
}
