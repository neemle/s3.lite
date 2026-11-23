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
use crate::cmd::erasure_decode::reader_at_shared::ReaderAtShared;
use crate::cmd::erasure_decode::parallel_reader::ParallelReader;

// newParallelReader returns parallelReader. `prefer` is empty or has one flag per reader: the flagged readers are
// tried first (a slice of another length is ignored).
pub(crate) fn new_parallel_reader(readers: Vec<Option<ReaderAtShared>>, erasure: &Erasure, offset: i64, total_length: i64, prefer: &[bool]) -> ParallelReader {
    let mut reader = ParallelReader {
        data_blocks: erasure.data_blocks,
        offset: (offset / erasure.block_size) * erasure.shard_size(),
        shard_size: erasure.shard_size(),
        shard_file_size: erasure.shard_file_size(total_length),
        buf: vec![Vec::new(); readers.len()],
        reader_to_buf: (0..readers.len()).collect(),
        readers,
    };
    if prefer.len() == reader.readers.len() {
        reader.prefer_readers(prefer);
    }
    reader
}
