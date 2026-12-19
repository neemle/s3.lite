//! Shard file arithmetic at every block size boundary.

use super::support::{BLOCK, coder};
use crate::V1Shards;
use s3lite_ports::ports::shards::ShardFormat;
use s3lite_stored_model::{BlockSpan, ShardError, ShardGeometry};

const MIB: u64 = 1_048_576;

#[test]
fn shard_data_length_follows_the_blocks() {
    let third = 349_526;
    let expected = [
        (0, 0),
        (1, 1),
        (3, 1),
        (4, 2),
        (MIB - 1, third - 1),
        (MIB, third),
        (MIB + 1, third + 1),
        (2 * MIB, 2 * third),
        (2 * MIB + 4, 2 * third + 2),
    ];
    let coder = coder(3, 2, BLOCK);
    for (stored, data) in expected {
        assert_eq!(coder.data_length(Some(stored)), Ok(Some(data)), "{stored}");
    }
}

/// Lengths of shard files in the tracked sample volumes.
#[test]
fn shard_file_length_is_the_data_and_one_hash_per_block() {
    let expected = [
        (3, 2, 644_520, 214_872),
        (7, 5, 5 * MIB, 749_145),
        (1, 0, 307_360, 307_392),
        (2, 2, 307_360, 153_712),
        (2, 2, 5 * MIB, 2_621_600),
        (2, 2, MIB, 524_320),
        (2, 2, 12, 38),
        (2, 2, 0, 0),
    ];
    for (data_shards, parity_shards, stored, file) in expected {
        let coder = coder(data_shards, parity_shards, BLOCK);
        assert_eq!(coder.file_length(Some(stored)), Ok(Some(file)), "{stored}");
    }
}

#[test]
fn an_unknown_length_stays_unknown() {
    let coder = coder(2, 2, BLOCK);
    assert_eq!(coder.data_length(None), Ok(None));
    assert_eq!(coder.file_length(None), Ok(None));
}

#[test]
fn a_length_no_file_can_have_is_refused() {
    let coder = coder(1, 0, 1);
    let refused = Err(ShardError::Invalid("length out of range"));
    assert_eq!(coder.file_length(Some(u64::MAX)), refused);
    assert_eq!(
        coder.block_span(u64::MAX, u64::MAX - 1),
        Err(ShardError::Invalid("length out of range"))
    );
}

fn span(offset: u64, chunk_length: u64, block_length: u64) -> Option<BlockSpan> {
    Some(BlockSpan {
        offset,
        chunk_length,
        block_length,
    })
}

#[test]
fn every_block_has_its_place_in_the_shard_file() {
    let coder = coder(3, 2, 64);
    let stored = 2 * 64 + 5;
    assert_eq!(coder.block_span(stored, 0), Ok(span(0, 32 + 22, 64)));
    assert_eq!(coder.block_span(stored, 1), Ok(span(54, 32 + 22, 64)));
    assert_eq!(coder.block_span(stored, 2), Ok(span(108, 32 + 2, 5)));
    assert_eq!(coder.block_span(stored, 3), Ok(None));
    assert_eq!(coder.block_span(128, 1), Ok(span(54, 54, 64)));
    assert_eq!(coder.block_span(128, 2), Ok(None));
    assert_eq!(coder.block_span(0, 0), Ok(None));
    assert_eq!(coder.block_span(stored, u64::MAX), Ok(None));
}

fn refusal(data_shards: u8, parity_shards: u8, block_size: i64) -> Option<ShardError> {
    let geometry = ShardGeometry {
        data_shards,
        parity_shards,
        block_size,
    };
    V1Shards.coder(geometry).err()
}

/// What the server codes: at least one data shard, at most 256 shards of both kinds, a positive block size.
#[test]
fn a_geometry_no_version_record_may_hold_is_refused() {
    let invalid = |what| Some(ShardError::Invalid(what));
    assert_eq!(refusal(0, 0, BLOCK), invalid("no data shards"));
    assert_eq!(refusal(200, 57, BLOCK), invalid("more than 256 shards"));
    assert_eq!(refusal(255, 255, BLOCK), invalid("more than 256 shards"));
    assert_eq!(refusal(2, 2, 0), invalid("block size not positive"));
    assert_eq!(refusal(2, 2, -1), invalid("block size not positive"));
    for (data_shards, parity_shards) in [(1, 0), (2, 3), (8, 8), (9, 8), (128, 128)] {
        assert_eq!(refusal(data_shards, parity_shards, BLOCK), None, "{data_shards}+{parity_shards}");
    }
}

#[test]
fn a_shard_of_a_full_block_is_the_block_divided_among_the_data_shards() {
    assert_eq!(coder(3, 2, BLOCK).shard_size(), 349_526);
    assert_eq!(coder(4, 2, BLOCK).shard_size(), 262_144);
    assert_eq!(coder(1, 0, 7).shard_size(), 7);
    assert_eq!(coder(2, 2, 5).shard_size(), 3);
}
