//! Reed-Solomon coding: construction guards, encode / reconstruct round trips, shard arithmetic and the block writer.
use crate::common::ctx;
use s3lite_erasure::cmd::{new_erasure, Erasure, ShardCoder, ShardError};
use s3lite_testkit::catch_panic;

fn payload(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 31 + 7) as u8).collect()
}

#[test]
fn new_erasure_refuses_nonsense_geometry() {
    let test_ctx = ctx();
    assert!(new_erasure(&test_ctx, 0, 2, 1 << 20).is_err(), "no data shards");
    assert!(
        new_erasure(&test_ctx, 2, 2, 0).is_err(),
        "zero block size would divide by zero downstream"
    );
    assert!(new_erasure(&test_ctx, 2, 2, -5).is_err(), "negative block size");
    assert!(new_erasure(&test_ctx, 200, 100, 1 << 20).is_err(), "more than 256 shards");
    assert!(
        new_erasure(&test_ctx, 4, 0, 1 << 20).is_ok(),
        "no parity is a legal single-copy layout"
    );
}

#[test]
fn shard_arithmetic_follows_the_block_layout() {
    let erasure = new_erasure(&ctx(), 4, 2, 1 << 20).unwrap();
    assert_eq!(erasure.shard_size(), (1 << 20) / 4);
    assert_eq!(erasure.shard_file_size(0), 0);
    assert_eq!(erasure.shard_file_size(-1), -1);
    // two full blocks and a 5-byte tail: 2 * shard + ceil(5 / 4)
    let total = 2 * (1 << 20) + 5;
    assert_eq!(erasure.shard_file_size(total), 2 * erasure.shard_size() + 2);
    // reading the first byte needs one shard block, capped by the file size
    assert_eq!(erasure.shard_file_offset(0, 1, total), erasure.shard_size());
    assert_eq!(erasure.shard_file_offset(0, total, total), erasure.shard_file_size(total));
}

#[test]
fn encode_then_reconstruct_data_shards_after_losing_up_to_parity_shards() {
    let erasure = new_erasure(&ctx(), 4, 2, 1 << 20).unwrap();
    let data = payload(10_001);
    let shards = erasure.encode_data(&ctx(), &data).unwrap();
    assert_eq!(shards.len(), 6);
    for lost in [vec![0usize], vec![1, 3], vec![0, 5], vec![4, 5]] {
        let mut partial = shards.clone();
        for i in &lost {
            partial[*i] = Vec::new();
        }
        erasure.decode_data_blocks(&mut partial).unwrap();
        let mut out = Vec::new();
        for test_partial in &partial[..4] {
            out.extend_from_slice(test_partial);
        }
        out.truncate(data.len());
        assert_eq!(out, data, "lost shards {lost:?}");
    }
}

#[test]
fn losing_more_than_parity_shards_is_an_error() {
    let erasure = new_erasure(&ctx(), 4, 2, 1 << 20).unwrap();
    let mut shards = erasure.encode_data(&ctx(), &payload(4096)).unwrap();
    for i in [0, 1, 2] {
        shards[i] = Vec::new();
    }
    assert!(erasure.decode_data_blocks(&mut shards).is_err());
}

#[test]
fn reconstruct_rebuilds_parity_shards_too() {
    let erasure = new_erasure(&ctx(), 3, 2, 1 << 20).unwrap();
    let shards = erasure.encode_data(&ctx(), &payload(999)).unwrap();
    let mut partial = shards.clone();
    partial[0] = Vec::new();
    partial[4] = Vec::new();
    erasure.decode_data_and_parity_blocks(&ctx(), &mut partial).unwrap();
    assert_eq!(partial, shards);
}

#[test]
fn empty_payload_encodes_to_empty_shards_and_decodes_to_nothing() {
    let erasure = new_erasure(&ctx(), 2, 2, 1 << 20).unwrap();
    let mut shards = erasure.encode_data(&ctx(), &[]).unwrap();
    assert_eq!(shards, vec![Vec::<u8>::new(); 4]);
    erasure.decode_data_blocks(&mut shards).unwrap();
}

#[test]
fn decoding_without_missing_or_without_any_shard_changes_nothing() {
    let erasure = new_erasure(&ctx(), 4, 2, 1 << 20).unwrap();
    let shards = erasure.encode_data(&ctx(), &payload(4096)).unwrap();
    let mut complete = shards.clone();
    erasure.decode_data_blocks(&mut complete).unwrap();
    assert_eq!(complete, shards, "every shard is there: nothing to rebuild");
    let mut nothing = vec![Vec::<u8>::new(); 6];
    erasure.decode_data_blocks(&mut nothing).unwrap();
    assert_eq!(nothing, vec![Vec::<u8>::new(); 6], "no shard at all is a payload of 0 bytes");
}

#[test]
fn shards_of_different_sizes_are_refused() {
    let erasure = new_erasure(&ctx(), 4, 2, 1 << 20).unwrap();
    let mut shards = erasure.encode_data(&ctx(), &payload(4096)).unwrap();
    shards[1].truncate(10);
    shards[0] = Vec::new();
    let error = erasure.decode_data_blocks(&mut shards).unwrap_err();
    assert!(error.to_string().contains("shard sizes do not match"), "{error}");
    let mut parity = erasure.encode_data(&ctx(), &payload(4096)).unwrap();
    parity[5].truncate(10);
    let error = erasure.decode_data_and_parity_blocks(&ctx(), &mut parity).unwrap_err();
    assert!(error.to_string().contains("shard sizes do not match"), "a short parity shard is caught even when nothing is missing: {error}");
}

#[test]
fn a_coder_without_parity_stores_the_data_and_loses_it_with_one_shard() {
    let erasure = new_erasure(&ctx(), 3, 0, 1 << 20).unwrap();
    let shards = erasure.encode_data(&ctx(), &payload(300)).unwrap();
    assert_eq!(shards.len(), 3);
    assert_eq!(shards.concat(), payload(300));
    let mut lost = shards;
    lost[1] = Vec::new();
    assert!(erasure.decode_data_blocks(&mut lost).is_err(), "there is no parity to rebuild from");
}

#[test]
fn the_empty_coder_of_a_heal_without_parts_has_no_geometry_and_encodes_nothing() {
    let erasure = Erasure::default();
    assert_eq!(erasure.shard_size(), 0);
    assert_eq!(erasure.shard_file_size(100), 0, "a zero block size does not divide by zero");
    assert_eq!(erasure.shard_file_size(-1), -1);
    assert!(erasure.encode_data(&ctx(), &payload(10)).is_err(), "no data shards");
}

#[test]
fn hostile_geometry_never_panics() {
    for (data_blocks, parity_blocks, bs) in [
        (1usize, 0usize, 1i64),
        (1, 255, 1),
        (255, 1, 1),
        (3, 3, i64::MAX),
        (7, 1, 3),
    ] {
        let panic_result = catch_panic(|| {
            if let Ok(erasure) = new_erasure(&ctx(), data_blocks, parity_blocks, bs) {
                let _ = erasure.shard_size();
                let _ = erasure.shard_file_size(i64::MAX / 2);
                let _ = erasure.shard_file_offset(0, 10, 100);
            }
        });
        assert!(panic_result.is_ok(), "({data_blocks},{parity_blocks},{bs}): {panic_result:?}");
    }
}

#[test]
fn the_shard_io_of_a_coder_carries_its_pool_and_the_drive_timeout() {
    let erasure = new_erasure(&ctx(), 2, 2, 1 << 20).unwrap();
    let io = erasure.shard_io(std::time::Duration::from_secs(9));
    assert_eq!(io.drive_timeout, std::time::Duration::from_secs(9));
    assert!(std::sync::Arc::ptr_eq(&io.pool, &erasure.pool));
}

#[test]
fn the_shard_coder_refuses_what_it_cannot_split_encode_or_reconstruct() {
    assert_eq!(ShardCoder::new(0, 2).err(), Some(ShardError::InvShardNum));
    assert_eq!(ShardCoder::new(200, 100).err(), Some(ShardError::MaxShardNum));
    let coder = ShardCoder::new(3, 2).unwrap();
    assert_eq!(coder.split(&[]).unwrap_err(), ShardError::ShortData);
    let mut shards = coder.split(&payload(30)).unwrap();
    assert_eq!(shards.len(), 5);
    assert_eq!(coder.encode(&mut shards[..4]).unwrap_err(), ShardError::TooFewShards, "one shard per slot");
    assert_eq!(coder.reconstruct(&mut shards[..4]).unwrap_err(), ShardError::TooFewShards);
    let mut with_hole = shards.clone();
    with_hole[1] = Vec::new();
    assert_eq!(coder.encode(&mut with_hole).unwrap_err(), ShardError::ShardNoData, "encoding needs every shard");
    let mut nothing = vec![Vec::new(); 5];
    assert_eq!(coder.reconstruct(&mut nothing).unwrap_err(), ShardError::ShardNoData, "no shard at all");
    coder.encode(&mut shards).unwrap();
    shards[4] = Vec::new();
    coder.reconstruct(&mut shards).unwrap();
    assert!(shards.iter().all(|shard| shard.len() == 10), "the lost parity shard is back");
}

#[test]
fn codec_failures_map_to_the_errors_of_the_engine() {
    use reed_solomon_erasure::Error as Codec;
    assert_eq!(ShardError::from(Codec::IncorrectShardSize), ShardError::ShardSize);
    assert_eq!(ShardError::from(Codec::EmptyShard), ShardError::ShardNoData);
    assert_eq!(ShardError::from(Codec::TooFewShards), ShardError::TooFewShards);
    assert_eq!(ShardError::from(Codec::TooFewShardsPresent), ShardError::TooFewShards);
    assert_eq!(ShardError::from(Codec::TooManyShards), ShardError::Codec(Codec::TooManyShards));
}

#[test]
fn a_shard_set_of_the_wrong_length_cannot_be_reconstructed() {
    let erasure = new_erasure(&ctx(), 4, 2, 1 << 20).unwrap();
    let mut shards = erasure.encode_data(&ctx(), &payload(400)).unwrap();
    shards.pop();
    shards[0] = Vec::new();
    assert!(erasure.decode_data_blocks(&mut shards).is_err());
}

#[test]
fn the_empty_coder_cannot_rebuild_anything() {
    let erasure = Erasure::default();
    let mut missing = vec![vec![1u8, 2], Vec::new()];
    assert!(erasure.decode_data_blocks(&mut missing).is_err());
    assert!(erasure.decode_data_and_parity_blocks(&ctx(), &mut missing).is_err());
}
