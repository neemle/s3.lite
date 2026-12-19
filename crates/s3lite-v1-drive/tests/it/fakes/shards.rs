use super::Fuse;
use s3lite_ports::ports::shards::{ShardCoder, ShardDigest, ShardFormat};
use s3lite_stored_model::{
    BlockSpan, DecodedShards, ScanDepth, SetPlacement, ShardError, ShardGeometry, ShardSource, ShardState,
    WholeFileDigest,
};
use std::ops::Range;

/// A shard file holds the data share of a part and four bytes of hash; a byte of all ones is damage.
pub struct FakeShards {
    fuse: Fuse,
}

impl FakeShards {
    pub fn new(fuse: Fuse) -> Self {
        Self { fuse }
    }
}

struct FakeCoder {
    fuse: Fuse,
    data: u64,
}

impl FakeCoder {
    fn check(&self) -> Result<(), ShardError> {
        if self.fuse.blows() {
            return Err(ShardError::Invalid("fuse"));
        }
        Ok(())
    }
}

impl ShardFormat for FakeShards {
    fn set_of(&self, _: &[u8], _: &SetPlacement) -> Result<usize, ShardError> {
        Ok(0)
    }

    fn distribution(&self, _: &str, _: &[u8], _: usize) -> Result<Vec<u8>, ShardError> {
        Ok(Vec::new())
    }

    fn coder(&self, geometry: ShardGeometry) -> Result<Box<dyn ShardCoder>, ShardError> {
        let coder = FakeCoder {
            fuse: self.fuse.clone(),
            data: u64::from(geometry.data_shards),
        };
        coder.check()?;
        Ok(Box::new(coder))
    }

    fn digest(&self, _: WholeFileDigest) -> Box<dyn ShardDigest> {
        Box::new(NoDigest)
    }
}

/// The drive never hashes a whole shard file.
struct NoDigest;

impl ShardDigest for NoDigest {
    fn update(&mut self, _: &[u8]) {}

    fn sum(&self) -> Vec<u8> {
        Vec::new()
    }

    fn reset(&mut self) {}
}

fn unused<T>() -> Result<T, ShardError> {
    Err(ShardError::Invalid("unused"))
}

impl ShardCoder for FakeCoder {
    fn shard_size(&self) -> u64 {
        0
    }

    fn read_data_length(&self, _: u64, _: std::ops::Range<u64>) -> Result<u64, ShardError> {
        unused()
    }

    fn data_length(&self, stored_length: Option<u64>) -> Result<Option<u64>, ShardError> {
        self.check()?;
        Ok(stored_length.map(|length| length.div_ceil(self.data)))
    }

    fn file_length(&self, stored_length: Option<u64>) -> Result<Option<u64>, ShardError> {
        Ok(stored_length.map(|length| length.div_ceil(self.data) + 4))
    }

    fn block_span(&self, _: u64, _: u64) -> Result<Option<BlockSpan>, ShardError> {
        unused()
    }

    fn encode_block(&self, _: &[u8]) -> Result<Vec<Vec<u8>>, ShardError> {
        unused()
    }

    fn encode_part(&self, _: &[u8]) -> Result<Vec<Vec<u8>>, ShardError> {
        unused()
    }

    fn chunk_hash(&self, _: &[u8]) -> [u8; 32] {
        [0; 32]
    }

    fn split_block(&self, _: &[u8]) -> Result<Vec<Vec<u8>>, ShardError> {
        unused()
    }

    fn rebuild_data(&self, _: &mut [Vec<u8>]) -> Result<(), ShardError> {
        unused()
    }

    fn rebuild_all(&self, _: &mut [Vec<u8>]) -> Result<(), ShardError> {
        unused()
    }

    fn decode_block(&self, _: u64, _: &[Option<&[u8]>]) -> Result<DecodedShards, ShardError> {
        unused()
    }

    fn decode_range_preferring(
        &self,
        _: u64,
        _: Range<u64>,
        _: &[ShardSource<'_>],
        _: &[bool],
    ) -> Result<DecodedShards, ShardError> {
        unused()
    }

    fn read_length(&self, _: u64, _: Range<u64>) -> Result<u64, ShardError> {
        unused()
    }

    fn decode_range(&self, _: u64, _: Range<u64>, _: &[ShardSource<'_>]) -> Result<DecodedShards, ShardError> {
        unused()
    }

    fn decode_part(&self, _: u64, _: &[ShardSource<'_>]) -> Result<DecodedShards, ShardError> {
        unused()
    }

    fn scan(&self, stored_length: u64, _: ScanDepth, shard: ShardSource<'_>) -> Result<ShardState, ShardError> {
        self.check()?;
        Ok(match shard {
            ShardSource::Absent => ShardState::Missing,
            ShardSource::Drive(bytes) | ShardSource::Memory(bytes) => {
                if bytes.is_empty() {
                    ShardState::Missing
                } else if bytes.len() as u64 != stored_length.div_ceil(self.data) + 4 {
                    ShardState::Short
                } else if bytes.contains(&0xff) {
                    ShardState::Damaged
                } else {
                    ShardState::Sound
                }
            }
        })
    }

    fn check_size(&self, stored_length: u64, file_length: u64) -> ShardState {
        if file_length < stored_length.div_ceil(self.data) {
            return ShardState::Short;
        }
        ShardState::Sound
    }
}
