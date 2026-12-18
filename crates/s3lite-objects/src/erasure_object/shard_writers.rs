use crate::prelude::*;
use crate::*;
use crate::prelude::Arc;
use crate::prelude::Mutex;
use crate::internal::grid;
use crate::erasure_object::info_version::g14_ignored_targets;
use crate::erasure_object::disk_set::DiskSet;
use crate::erasure_object::inline_buffers::InlineBuffers;

// The erasure coder of an upload together with the writers of its shards.
pub(super) struct ShardWriters {
    pub(super) erasure: Erasure,
    pub(super) writers: Vec<Option<ShardWriter>>,
    pub(super) inline_buffers: InlineBuffers,
}

impl ShardWriters {
pub(super) fn new(erasure: Erasure, disk_count: usize, inline: bool) -> Self {
        let inline_buffers = if inline { vec![None; disk_count] } else { Vec::new() };
        ShardWriters { erasure, writers: (0..disk_count).map(|_| None).collect(), inline_buffers }
    }

// Shards of small objects stay in memory and travel inside the metadata.
    pub(super) fn open_inline(&mut self, index: usize, shard_file_size: i64) -> Result<()> {
        // TODO(port): grid.GetByteBufferCap / grid.PutByteBuffer pooling is not mirrored
        // the size of a compressed part is not known (-1)
        let pooled = grid::get_byte_buffer_cap(usize::try_from(shard_file_size).unwrap_or(0) + 64);
        let buffer = Arc::new(Mutex::new(Vec::with_capacity(pooled.capacity())));
        self.writers[index] = Some(new_streaming_bitrot_writer_buffer(buffer.clone(), self.erasure.shard_size()?));
        self.inline_buffers[index] = Some(buffer);
        Ok(())
    }

// Encodes the source into the shards, closes the writers and reduces the write errors to the quorum verdict.
    pub(super) async fn encode(&mut self, source: &mut (dyn tokio::io::AsyncRead + Send + Unpin), buffer: &mut [u8], write_quorum: i64) -> Result<i64> {
        let encoded = self.erasure.encode_value(&GLOBAL_CONTEXT, source, EncodeSink { writers: &mut self.writers, quorum: write_quorum }, buffer).await;
        let mut close_errors = close_bitrot_writers(&mut self.writers).await;
        let written = encoded?;
        match reduce_write_quorum_errs(&GLOBAL_CONTEXT, &mut close_errors, &g14_ignored_targets(), write_quorum) {
            Some(close_error) => Err(close_error),
            None => Ok(written),
        }
    }

// A drive whose shard could not be written does not take part in the commit.
    pub(super) fn retain_online(&self, online_disks: &mut DiskSet) {
        for (disk, writer) in online_disks.iter_mut().zip(&self.writers) {
            if writer.is_none() {
                *disk = None;
            }
        }
    }
}
