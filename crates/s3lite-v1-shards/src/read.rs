//! Reading: every shard is judged, and a block is served by any data shard count of the sound ones.

use crate::bitrot;
use crate::coder::Coder;
use s3lite_stored_model::{DecodedShards, ShardError, ShardState};

impl Coder {
    fn one_per_shard(&self, inputs: &[Option<&[u8]>]) -> Result<(), ShardError> {
        if inputs.len() != self.geometry.total_shards() {
            return Err(ShardError::Invalid("one input per shard is needed"));
        }
        Ok(())
    }

    /// The bytes of a block from its chunks; a chunk that does not hold turns its sound shard into what is wrong.
    fn block_data(
        &self,
        block_length: u64,
        chunks: &[Option<&[u8]>],
        states: &mut [ShardState],
    ) -> Result<Vec<u8>, ShardError> {
        let length = self.geometry.shard_length(block_length) as usize;
        let mut shards = vec![None; chunks.len()];
        for ((chunk, state), shard) in chunks.iter().zip(states).zip(&mut shards) {
            match chunk.map(|chunk| bitrot::open(chunk, length)) {
                Some(Ok(sound)) => *shard = Some(sound.to_vec()),
                Some(Err(fault)) if *state == ShardState::Sound => *state = fault,
                Some(Err(_)) | None => {}
            }
        }
        if length == 0 {
            return Ok(Vec::new());
        }
        let sound = shards.iter().flatten().count();
        let needed = self.geometry.data_shards();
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
        self.one_per_shard(chunks)?;
        let given = |chunk: &Option<&[u8]>| chunk.map_or(ShardState::Missing, |_| ShardState::Sound);
        let mut states: Vec<_> = chunks.iter().map(given).collect();
        let data = self.block_data(block_length, chunks, &mut states);
        data.map(|data| DecodedShards { data, states })
    }
}
