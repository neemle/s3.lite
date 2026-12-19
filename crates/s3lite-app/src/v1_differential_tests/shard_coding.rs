//! Shard files, their lengths and the rebuilding of lost shards.

use super::shard_support::{BLOCK, new_coder, old_coder, old_files, pattern};
use s3lite_ctx::Ctx;
use s3lite_erasure::cmd::new_erasure;
use s3lite_ports::ports::shards::ShardFormat;
use s3lite_stored_model::ShardGeometry;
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
