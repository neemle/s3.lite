//! Shard files, their lengths and the rebuilding of lost shards.

use super::shard_support::{BLOCK, new_coder, old_coder, old_files, pattern};
use s3lite_ctx::Ctx;
use s3lite_erasure::cmd::new_erasure;
use s3lite_ports::ports::shards::ShardFormat;
use s3lite_stored_model::ShardGeometry;
use s3lite_types::reloc::erasure::{HIGHWAY_HASH256_S, bitrot_shard_file_size};
use s3lite_v1_shards::V1Shards;

const GEOMETRIES: [(u8, u8); 6] = [(1, 0), (2, 0), (2, 2), (3, 2), (4, 4), (8, 8)];
const LENGTHS: [usize; 8] = [0, 1, 5, 63, 64, 65, 128, 199];

#[tokio::test]
async fn both_write_the_same_shard_files() {
    for (data_shards, parity_shards) in GEOMETRIES {
        let (old, new) = (old_coder(data_shards, parity_shards), new_coder(data_shards, parity_shards));
        for length in LENGTHS {
            let part = pattern(length);
            let expected = old_files(&old, &part).await;
            assert_eq!(new.encode_part(&part), Ok(expected), "{data_shards}+{parity_shards} {length}");
        }
    }
}

/// The length of a shard file as the server computes it from the part length.
fn old_file_length(data_shards: u8, parity_shards: u8, length: i64) -> u64 {
    let old = old_coder(data_shards, parity_shards);
    let data = old.shard_file_size(length);
    bitrot_shard_file_size(data, old.shard_size(), HIGHWAY_HASH256_S) as u64
}

#[test]
fn both_give_a_shard_file_the_same_length() {
    for (data_shards, parity_shards) in GEOMETRIES {
        let new = new_coder(data_shards, parity_shards);
        for length in LENGTHS {
            let expected = old_file_length(data_shards, parity_shards, length as i64);
            assert_eq!(new.file_length(Some(length as u64)), Ok(Some(expected)), "{length}");
        }
    }
}

/// How far into a shard file the server opens a read of the bytes `start..end`.
fn old_read_length(total: i64, start: i64, end: i64) -> u64 {
    let old = old_coder(3, 2);
    let data = old.shard_file_offset(start, end - start, total);
    bitrot_shard_file_size(data, old.shard_size(), HIGHWAY_HASH256_S) as u64
}

#[test]
fn both_open_a_range_read_up_to_the_same_length() {
    let new = new_coder(3, 2);
    let total = 3 * BLOCK + 7;
    for (start, end) in [(0, 1), (0, BLOCK), (5, 70), (BLOCK, 2 * BLOCK), (100, total), (0, total)] {
        let wanted = start as u64..end as u64;
        let expected = old_read_length(total, start, end);
        assert_eq!(new.read_length(total as u64, wanted), Ok(expected), "{start}..{end}");
    }
}

#[test]
fn both_give_a_shard_the_same_size_and_a_range_read_the_same_data_length() {
    let total = 3 * BLOCK + 7;
    for (data_shards, parity_shards) in GEOMETRIES {
        let (old, new) = (old_coder(data_shards, parity_shards), new_coder(data_shards, parity_shards));
        assert_eq!(new.shard_size() as i64, old.shard_size(), "{data_shards}+{parity_shards}");
        for (start, end) in [(0, 1), (0, BLOCK), (5, 70), (BLOCK, 2 * BLOCK), (100, total), (0, total), (total, total)] {
            let expected = old.shard_file_offset(start, end - start, total);
            let got = new.read_data_length(total as u64, start as u64..end as u64);
            assert_eq!(got, Ok(expected as u64), "{data_shards}+{parity_shards} {start}..{end}");
        }
    }
}

/// Whether both rebuild the block from the shards left when those in `lost` are gone.
fn rebuilt(block: &[u8], lost: u32) -> (Option<Vec<u8>>, Option<Vec<u8>>) {
    let (old, new) = (old_coder(3, 2), new_coder(3, 2));
    let kept = |i: usize| lost & (1 << i) == 0;
    let mut shards = old.encode_data(&Ctx::background(), block).unwrap();
    shards.iter_mut().enumerate().filter(|(i, _)| !kept(*i)).for_each(|(_, shard)| shard.clear());
    let decoded = old.decode_data_blocks(&mut shards).ok();
    let old_data = decoded.map(|()| shards[..3].concat()[..block.len()].to_vec());
    let chunks = new.encode_block(block).unwrap();
    let given: Vec<_> = chunks.iter().enumerate().map(|(i, chunk)| kept(i).then_some(chunk.as_slice())).collect();
    let new_data = new.decode_block(block.len() as u64, &given).ok();
    (old_data, new_data.map(|decoded| decoded.data))
}

#[test]
fn both_rebuild_a_block_from_any_three_of_five_shards() {
    let block = pattern(50);
    for lost in (0..32u32).filter(|mask| (1..=2).contains(&mask.count_ones())) {
        let (old, new) = rebuilt(&block, lost);
        assert_eq!(old.as_deref(), Some(block.as_slice()), "{lost:b}");
        assert_eq!(new, old, "{lost:b}");
    }
}

/// More parity than data and more than 16 shards are coded by the server, and now by the crate with the same files.
#[tokio::test]
async fn both_code_more_parity_than_data_and_more_than_sixteen_shards() {
    for (data_shards, parity_shards) in [(2, 3), (1, 5), (9, 8), (20, 12)] {
        let part = pattern(150);
        let expected = old_files(&old_coder(data_shards, parity_shards), &part).await;
        assert_eq!(new_coder(data_shards, parity_shards).encode_part(&part), Ok(expected));
    }
}

/// Neither takes a geometry without data shards or with more than 256 shards.
#[test]
fn both_refuse_a_geometry_without_data_or_beyond_256_shards() {
    for (data_shards, parity_shards) in [(0u8, 0u8), (0, 3), (200, 57), (255, 255)] {
        let old = new_erasure(&Ctx::background(), data_shards.into(), parity_shards.into(), BLOCK);
        let geometry = ShardGeometry {
            data_shards,
            parity_shards,
            block_size: BLOCK,
        };
        assert!(old.is_err() && V1Shards.coder(geometry).is_err(), "{data_shards}+{parity_shards}");
    }
}
