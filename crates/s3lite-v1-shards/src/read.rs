//! Reading: a block is served by the first data shard count of sound shards, and a shard that fails stays out.

use crate::bitrot;
use crate::coder::Coder;
use s3lite_stored_model::{BlockSpan, DecodedShards, ShardError, ShardSource, ShardState};
use std::ops::Range;

/// The bytes of a shard; an absent one has none and is never asked for them.
fn file_of<'bytes>(source: &ShardSource<'bytes>) -> &'bytes [u8] {
    match *source {
        ShardSource::Absent => &[],
        ShardSource::Drive(file) | ShardSource::Memory(file) => file,
    }
}

/// The chunk of a block in a shard file that holds it in full.
pub fn chunk_in<'bytes>(file: &'bytes [u8], span: &BlockSpan) -> Option<&'bytes [u8]> {
    let from = span.offset as usize;
    file.get(from..from + span.chunk_length as usize)
}

/// The order shards are asked in: each flagged shard at hand changes places with the first one not yet placed.
fn read_order(shards: &[ShardSource<'_>], prefer: &[bool]) -> Vec<usize> {
    let mut order: Vec<_> = (0..shards.len()).collect();
    if prefer.len() != shards.len() {
        return order;
    }
    let preferred = |i: &usize| prefer[*i] && !matches!(shards[*i], ShardSource::Absent);
    for (next, i) in (0..shards.len()).filter(preferred).enumerate() {
        order.swap(next, i);
    }
    order
}

impl Coder {
    fn one_per_shard(&self, count: usize) -> Result<(), ShardError> {
        if count != self.geometry.total_shards() {
            return Err(ShardError::Invalid("one input per shard is needed"));
        }
        Ok(())
    }

    /// The bytes of a block. Shards are taken in the order given until there are enough; only shards still sound are
    /// asked for, and one whose chunk does not hold is marked with what is wrong.
    fn block_data<'bytes>(
        &self,
        block_length: u64,
        (order, states): (&[usize], &mut [ShardState]),
        chunk_of: impl Fn(usize) -> Option<&'bytes [u8]>,
    ) -> Result<Vec<u8>, ShardError> {
        let length = self.geometry.shard_length(block_length) as usize;
        let needed = self.geometry.data_shards();
        let mut shards = vec![None; states.len()];
        let mut sound = 0;
        for &i in order {
            let (state, shard) = (&mut states[i], &mut shards[i]);
            if sound == needed || *state != ShardState::Sound {
                continue;
            }
            let chunk = chunk_of(i).ok_or(ShardState::Short);
            match chunk.and_then(|chunk| bitrot::open(chunk, length)) {
                Ok(open) => *shard = Some(open.to_vec()),
                Err(fault) => *state = fault,
            }
            sound += usize::from(shard.is_some());
        }
        if length == 0 {
            return Ok(Vec::new());
        }
        if sound < needed {
            return Err(ShardError::TooFewShards { sound, needed });
        }
        self.matrix.join(shards).map(|mut data| {
            data.truncate(block_length as usize);
            data
        })
    }

    pub(crate) fn read_block(&self, block_length: u64, chunks: &[Option<&[u8]>]) -> Result<DecodedShards, ShardError> {
        self.within_block_size(block_length)?;
        self.one_per_shard(chunks.len())?;
        let given = |chunk: &Option<&[u8]>| chunk.map_or(ShardState::Missing, |_| ShardState::Sound);
        let mut states: Vec<_> = chunks.iter().map(given).collect();
        let order: Vec<_> = (0..chunks.len()).collect();
        let data = self.block_data(block_length, (&order, &mut states), |i| chunks[i]);
        data.map(|data| DecodedShards { data, states })
    }

    /// The shard file length a read of `wanted` asks of a drive: up to the block after the one its end falls in.
    pub(crate) fn needed_length(&self, stored_length: u64, wanted: &Range<u64>) -> Result<u64, ShardError> {
        Self::within_part(stored_length, wanted)?;
        self.geometry.framed_prefix(stored_length, wanted.end)
    }

    /// The same without the hashes: the bytes of shard data a read of `wanted` asks of a drive.
    pub(crate) fn needed_data_length(&self, stored_length: u64, wanted: &Range<u64>) -> Result<u64, ShardError> {
        Self::within_part(stored_length, wanted)?;
        Ok(self.geometry.data_prefix(stored_length, wanted.end))
    }

    fn within_part(stored_length: u64, wanted: &Range<u64>) -> Result<(), ShardError> {
        if wanted.start > wanted.end || wanted.end > stored_length {
            return Err(ShardError::Invalid("range outside the part"));
        }
        Ok(())
    }

    /// What can be said of each shard before any block is read.
    fn before_reading(shards: &[ShardSource<'_>], needed: u64) -> Vec<ShardState> {
        let judged = |shard: &ShardSource<'_>| match shard {
            ShardSource::Absent => ShardState::Missing,
            ShardSource::Drive(file) if (file.len() as u64) < needed => ShardState::Short,
            ShardSource::Drive(_) | ShardSource::Memory(_) => ShardState::Sound,
        };
        shards.iter().map(judged).collect()
    }

    /// Reads the blocks that `wanted` covers and stops at the first one the shards cannot serve.
    pub(crate) fn read_range(
        &self,
        stored_length: u64,
        wanted: Range<u64>,
        shards: &[ShardSource<'_>],
        prefer: &[bool],
    ) -> Result<DecodedShards, ShardError> {
        self.one_per_shard(shards.len())?;
        let order = read_order(shards, prefer);
        let needed = self.needed_length(stored_length, &wanted)?;
        let mut states = Self::before_reading(shards, needed);
        let files: Vec<_> = shards.iter().map(file_of).collect();
        let mut data = Vec::new();
        let mut at = wanted.start;
        while at < wanted.end {
            let block = at / self.geometry.block_size();
            let start = block * self.geometry.block_size();
            let span = self
                .geometry
                .span_at(block * self.geometry.stride(), stored_length - start);
            let chunk_of = |i: usize| chunk_in(files[i], &span);
            let bytes = self.block_data(span.block_length, (&order, &mut states), chunk_of)?;
            let end = span.block_length.min(wanted.end - start);
            data.extend_from_slice(&bytes[(at - start) as usize..end as usize]);
            at = start + end;
        }
        Ok(DecodedShards { data, states })
    }
}
