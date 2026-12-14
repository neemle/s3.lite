//! The coding of one geometry: blocks into chunks, parts into shard files.

use crate::bitrot;
use crate::geometry::Geometry;
use crate::matrix::Matrix;
use s3lite_ports::ports::shards::ShardCoder;
use s3lite_stored_model::{BlockSpan, DecodedShards, ScanDepth, ShardError, ShardGeometry, ShardSource, ShardState};
use std::ops::Range;

pub struct Coder {
    pub(crate) geometry: Geometry,
    pub(crate) matrix: Matrix,
}

impl Coder {
    pub fn new(wanted: ShardGeometry) -> Result<Self, ShardError> {
        Geometry::new(wanted).map(|geometry| Self {
            matrix: Matrix::new(&geometry),
            geometry,
        })
    }

    pub(crate) fn within_block_size(&self, block_length: u64) -> Result<(), ShardError> {
        if block_length > self.geometry.block_size() {
            return Err(ShardError::Invalid("block longer than the block size"));
        }
        Ok(())
    }

    /// Data shard `shard` of a block: its piece of the block, zeros where the block has ended.
    fn data_shard(block: &[u8], shard: usize, length: usize) -> Vec<u8> {
        let from = block.len().min(shard * length);
        let mut piece = block[from..block.len().min(from + length)].to_vec();
        piece.resize(length, 0);
        piece
    }

    /// One chunk per shard of a block no longer than the block size.
    fn chunks(&self, block: &[u8]) -> Result<Vec<Vec<u8>>, ShardError> {
        if block.is_empty() {
            return Ok(vec![Vec::new(); self.geometry.total_shards()]);
        }
        let length = self.geometry.shard_length(block.len() as u64) as usize;
        let shards = 0..self.geometry.data_shards();
        let data: Vec<_> = shards.map(|shard| Self::data_shard(block, shard, length)).collect();
        self.matrix.parity(&data).map(|parity| {
            let framed = data.iter().chain(&parity).map(|shard| bitrot::frame(shard));
            framed.collect()
        })
    }

    fn appended(mut files: Vec<Vec<u8>>, chunks: Vec<Vec<u8>>) -> Vec<Vec<u8>> {
        for (file, chunk) in files.iter_mut().zip(chunks) {
            file.extend_from_slice(&chunk);
        }
        files
    }
}

impl ShardCoder for Coder {
    fn data_length(&self, stored_length: Option<u64>) -> Result<Option<u64>, ShardError> {
        Ok(stored_length.map(|stored| self.geometry.data_length(stored)))
    }

    fn file_length(&self, stored_length: Option<u64>) -> Result<Option<u64>, ShardError> {
        stored_length
            .map(|stored| self.geometry.file_length(stored))
            .transpose()
    }

    fn block_span(&self, stored_length: u64, block: u64) -> Result<Option<BlockSpan>, ShardError> {
        self.geometry.block_span(stored_length, block)
    }

    fn encode_block(&self, block: &[u8]) -> Result<Vec<Vec<u8>>, ShardError> {
        self.within_block_size(block.len() as u64)
            .and_then(|()| self.chunks(block))
    }

    fn encode_part(&self, part: &[u8]) -> Result<Vec<Vec<u8>>, ShardError> {
        let size = usize::try_from(self.geometry.block_size()).unwrap_or(usize::MAX);
        let files = vec![Vec::new(); self.geometry.total_shards()];
        part.chunks(size).try_fold(files, |files, block| {
            self.chunks(block).map(|chunks| Self::appended(files, chunks))
        })
    }

    fn decode_block(&self, block_length: u64, chunks: &[Option<&[u8]>]) -> Result<DecodedShards, ShardError> {
        self.read_block(block_length, chunks)
    }

    fn read_length(&self, stored_length: u64, wanted: Range<u64>) -> Result<u64, ShardError> {
        self.needed_length(stored_length, &wanted)
    }

    fn decode_range(
        &self,
        stored_length: u64,
        wanted: Range<u64>,
        shards: &[ShardSource<'_>],
    ) -> Result<DecodedShards, ShardError> {
        self.read_range(stored_length, wanted, shards, &[])
    }

    fn decode_range_preferring(
        &self,
        stored_length: u64,
        wanted: Range<u64>,
        shards: &[ShardSource<'_>],
        prefer: &[bool],
    ) -> Result<DecodedShards, ShardError> {
        self.read_range(stored_length, wanted, shards, prefer)
    }

    fn decode_part(&self, stored_length: u64, shards: &[ShardSource<'_>]) -> Result<DecodedShards, ShardError> {
        self.read_range(stored_length, 0..stored_length, shards, &[])
    }

    fn scan(&self, stored_length: u64, depth: ScanDepth, shard: ShardSource<'_>) -> Result<ShardState, ShardError> {
        self.scanned(stored_length, depth, shard)
    }

    fn check_size(&self, stored_length: u64, file_length: u64) -> ShardState {
        self.by_size(stored_length, file_length)
    }
}
