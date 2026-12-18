//! The lengths of the shard files of a part, as the shard format of the on-disk form gives them.

use crate::prelude::Result;
use s3lite_ports::ports::shards::{ShardCoder, ShardFormat};
use s3lite_stored_model::{ShardError, ShardGeometry};
use s3lite_types::cmd::ErasureInfo;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_v1_shards::V1Shards;

/// Metadata whose erasure layout or part length the shard format refuses is corrupt: nothing is read from it, and no
/// length is made up for it.
fn corrupt(_: ShardError) -> crate::prelude::Error {
    StorageError::FileCorrupt.into()
}

fn coder(erasure: &ErasureInfo) -> std::result::Result<Box<dyn ShardCoder>, ShardError> {
    let shards = |count: usize| u8::try_from(count).map_err(|_| ShardError::Invalid("more than 256 shards"));
    V1Shards.coder(ShardGeometry {
        data_shards: shards(erasure.data_blocks)?,
        parity_shards: shards(erasure.parity_blocks)?,
        block_size: erasure.block_size,
    })
}

/// The bytes of a part of `size` bytes in one shard file, hashes not counted; `-1`, an unknown size, stays `-1`.
pub(crate) fn data_length(erasure: &ErasureInfo, size: i64) -> Result<i64> {
    let stored = if size == -1 { None } else { Some(u64::try_from(size).map_err(|_| corrupt(ShardError::Invalid("negative part size")))?) };
    let length = coder(erasure).and_then(|coder| coder.data_length(stored)).map_err(corrupt)?;
    // The shard bytes of a part never exceed the part, which is no longer than an i64 counts.
    length.map_or(Ok(-1), |length| Ok(i64::try_from(length)?))
}

/// The bytes of a shard file between two hashes.
pub(crate) fn shard_size(erasure: &ErasureInfo) -> Result<i64> {
    Ok(i64::try_from(coder(erasure).map_err(corrupt)?.shard_size())?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use s3lite_types::cmd::new_file_info;

    fn layout(data: usize, block: i64) -> ErasureInfo {
        ErasureInfo { data_blocks: data, parity_blocks: 2, block_size: block, ..Default::default() }
    }

    fn is_corrupt<T: std::fmt::Debug>(result: Result<T>) -> bool {
        s3lite_errkit::has(&result.unwrap_err(), &StorageError::FileCorrupt)
    }

    #[test]
    fn the_lengths_follow_the_block_size_and_the_data_shards() {
        let erasure = layout(4, 100);
        assert_eq!(shard_size(&erasure).unwrap(), 25);
        assert_eq!(data_length(&erasure, 0).unwrap(), 0);
        assert_eq!(data_length(&erasure, -1).unwrap(), -1);
        assert_eq!(data_length(&erasure, 100).unwrap(), 25);
        assert_eq!(data_length(&erasure, 250).unwrap(), 2 * 25 + 13);
        let standard = new_file_info("object", 2, 2).erasure;
        assert_eq!(data_length(&standard, 1000).unwrap(), 500);
    }

    #[test]
    fn a_layout_the_shard_format_refuses_is_corrupt_metadata() {
        for erasure in [layout(0, 100), layout(4, 0), layout(4, -1), layout(300, 100), ErasureInfo::default()] {
            assert!(is_corrupt(data_length(&erasure, 10)), "{erasure:?}");
            assert!(is_corrupt(shard_size(&erasure)), "{erasure:?}");
        }
        let too_many_parity = ErasureInfo { parity_blocks: 300, ..layout(4, 100) };
        assert!(is_corrupt(data_length(&too_many_parity, 10)));
    }

    #[test]
    fn a_part_size_no_file_can_have_is_corrupt_metadata() {
        assert!(is_corrupt(data_length(&layout(4, 100), -2)));
    }

    /// The oracle: the arithmetic of the original server, kept until the commit that removes it.
    #[test]
    fn the_lengths_are_those_of_the_original_arithmetic() {
        for (data, parity, block) in [(1, 0, 1), (2, 2, 5), (3, 2, 100), (4, 2, 1_048_576), (8, 8, 1_048_576), (255, 1, 7)] {
            let erasure = ErasureInfo { data_blocks: data, parity_blocks: parity, block_size: block, ..Default::default() };
            assert_eq!(shard_size(&erasure).unwrap(), erasure.shard_size(), "{data}+{parity} {block}");
            for size in [-1, 0, 1, 4, 5, 99, 100, 101, 250, 1_048_575, 1_048_576, 1_048_577, 5_000_001, i64::MAX / 2] {
                assert_eq!(data_length(&erasure, size).unwrap(), erasure.shard_file_size(size), "{data}+{parity} {block} {size}");
            }
        }
    }
}
