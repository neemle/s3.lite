use crate::cmd::erasure_coding::Erasure;
use crate::cmd::erasure_encode::MultiWriter;
use crate::prelude::{Error, Result};
use crate::cmd::bitrot_streaming::ShardWriter;
use crate::cmd::erasure_utils::write_data_blocks;
use s3lite_kernel::domain::kernel::miscutil::ceil_frac;
use s3lite_types::domain::types::typed_errors::RequestError;
use s3lite_ctx::Ctx;
use crate::cmd::erasure_decode::ReaderAtShared;
use crate::cmd::erasure_decode::ParallelReader;
use crate::cmd::erasure_decode::new_parallel_reader;
use crate::cmd::erasure_decode::DecodeRange;
use crate::cmd::erasure_decode::ReadPlan;
use crate::cmd::erasure_decode::DecodeRequest;

impl Erasure {
// Decode reads from readers, reconstructs data if needed and writes the data to the writer.
    // A set of preferred drives can be supplied. In that case they will be used and the data reconstructed.
    // Returns the bytes written and the error to report: a shard that was missing or corrupt although the data could be
    // rebuilt (`FileNotFound` / `FileCorrupt`, the caller queues a heal) or the failure that stopped the read.
    pub async fn decode_value(&self, _ctx: &Ctx, writer: &mut (dyn tokio::io::AsyncWrite + Send + Unpin), readers: Vec<Option<ReaderAtShared>>, request: &DecodeRequest<'_>) -> (i64, Option<Error>) {
        let DecodeRequest { range: DecodeRange { offset, length }, plan: ReadPlan { total_length, prefer } } = *request;
        if offset < 0 || length < 0 || offset.checked_add(length).is_none_or(|end| end > total_length) {
            return (-1, Some(RequestError::InvalidArgument.into()));
        }

        if length == 0 {
            return (0, None);
        }

        let mut reader = match new_parallel_reader(readers, self, offset, total_length, prefer) {
            Ok(reader) => reader,
            Err(error) => return (-1, Some(error)),
        };
        match self.decode_inner(writer, &mut reader, DecodeRange { offset, length }).await {
            Err(error) => (-1, Some(error)),
            Ok(healable) => (length, healable),
        }
    }

    // Write each requested block span and retain the first missing or corrupt shard
    // that reconstruction recovered so the caller can queue healing.
    async fn decode_inner(&self, writer: &mut (dyn tokio::io::AsyncWrite + Send + Unpin), reader: &mut ParallelReader, range: DecodeRange) -> Result<Option<Error>> {
        let mut healable: Option<Error> = None;
        let mut bufs: Vec<Vec<u8>> = Vec::new();
        for block in range.blocks(self.block_size) {
            let (block_offset, block_length) = range.block_span(self.block_size, block);
            if block_length == 0 {
                break;
            }

            let (buffers, damage) = reader.read_into(bufs).await?;
            bufs = buffers;
            healable = healable.or(damage);
            self.decode_data_blocks(&mut bufs)?;
            write_data_blocks(writer, &bufs, self.data_blocks, block_offset, block_length).await?;
        }
        Ok(healable)
    }

// Heal reads from readers, reconstruct shards and writes the data to the writers (the slots of the shards that are
    // not rebuilt are empty, a single writer is enough). The first damage the reads met is returned once every block
    // is written.
    pub async fn heal(&self, ctx: &Ctx, writers: &mut Vec<Option<ShardWriter>>, readers: Vec<Option<ReaderAtShared>>, plan: &ReadPlan<'_>) -> Result<()> {
        let ReadPlan { total_length, prefer } = *plan;
        let mut reader = new_parallel_reader(readers, self, 0, total_length, prefer)?;
        let mut sink = self.multi_writer(writers, 1)?;
        let result = self.heal_blocks(ctx, &mut sink, &mut reader, total_length).await;
        *writers = std::mem::take(&mut sink.writers); // writers slice is shared with the caller in the reference
        result
    }

// The block loop of Heal: the first healable error is returned once every block is written.
    async fn heal_blocks(&self, ctx: &Ctx, sink: &mut MultiWriter, reader: &mut ParallelReader, total_length: i64) -> Result<()> {
        let mut healable: Option<Error> = None;
        let mut bufs: Vec<Vec<u8>> = Vec::new();
        for _ in 0..ceil_frac(total_length, self.block_size) {
            let (buffers, damage) = reader.read_into(bufs).await?;
            bufs = buffers;
            healable = healable.or(damage);
            self.decode_data_and_parity_blocks(ctx, &mut bufs)?;
            sink.write_from(ctx, &bufs).await?;
        }
        healable.map_or(Ok(()), Err)
    }
}
