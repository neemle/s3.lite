//! The verification of a heal scan: by size alone, or the exact length and every block.

use crate::bitrot;
use crate::coder::Coder;
use crate::read::chunk_in;
use s3lite_stored_model::{ScanDepth, ShardError, ShardSource, ShardState};
use std::cmp::Ordering;

impl Coder {
    pub(crate) fn by_size(&self, stored_length: u64, file_length: u64) -> ShardState {
        if file_length < self.geometry.data_length(stored_length) {
            ShardState::Short
        } else {
            ShardState::Sound
        }
    }

    fn every_block_holds(&self, stored_length: u64, file: &[u8]) -> bool {
        let mut offset = 0;
        let mut remaining = stored_length;
        while remaining > 0 {
            let span = self.geometry.span_at(offset, remaining);
            let length = self.geometry.shard_length(span.block_length) as usize;
            if !chunk_in(file, &span).is_some_and(|chunk| bitrot::open(chunk, length).is_ok()) {
                return false;
            }
            offset += span.chunk_length;
            remaining -= span.block_length;
        }
        true
    }

    fn in_full(&self, stored_length: u64, file: &[u8]) -> Result<ShardState, ShardError> {
        let expected = self.geometry.file_length(stored_length)?;
        Ok(match (file.len() as u64).cmp(&expected) {
            Ordering::Less => ShardState::Short,
            Ordering::Equal if self.every_block_holds(stored_length, file) => ShardState::Sound,
            Ordering::Equal | Ordering::Greater => ShardState::Damaged,
        })
    }

    pub(crate) fn scanned(
        &self,
        stored_length: u64,
        depth: ScanDepth,
        shard: ShardSource<'_>,
    ) -> Result<ShardState, ShardError> {
        match (shard, depth) {
            (ShardSource::Absent, _) => Ok(ShardState::Missing),
            (ShardSource::Drive(file), ScanDepth::Normal) => Ok(self.by_size(stored_length, file.len() as u64)),
            (ShardSource::Drive(file), ScanDepth::Deep) | (ShardSource::Memory(file), _) => {
                self.in_full(stored_length, file)
            }
        }
    }
}
