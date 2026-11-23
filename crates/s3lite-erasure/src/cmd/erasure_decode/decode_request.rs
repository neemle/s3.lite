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
use crate::cmd::erasure_decode::decode_range::DecodeRange;
use crate::cmd::erasure_decode::read_plan::ReadPlan;

// One Decode call: the byte range to serve and the plan of the shard reads.
#[derive(Clone, Copy)]
pub struct DecodeRequest<'a> {
    pub range: DecodeRange,
    pub plan: ReadPlan<'a>,
}
