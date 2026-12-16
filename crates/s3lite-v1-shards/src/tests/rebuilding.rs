use super::support::{HASH, coder, pattern};
use s3lite_stored_model::ShardError;

/// The five shards of a block of ten bytes over three data and two parity shards, 4 bytes each.
fn shards() -> Vec<Vec<u8>> {
    coder(3, 2, 64).split_block(&pattern(10)).expect("splits")
}

#[test]
fn a_block_splits_into_data_shards_padded_with_zeros_and_parity_shards() {
    let block = pattern(10);
    let shards = shards();
    assert_eq!(shards.len(), 5);
    assert!(shards.iter().all(|shard| shard.len() == 4));
    let data = shards[..3].concat();
    assert_eq!(data[..10], block[..]);
    assert_eq!(data[10..], [0, 0]);
}

#[test]
fn the_chunks_of_a_block_are_its_shards_behind_their_hashes() {
    let chunks = coder(3, 2, 64).encode_block(&pattern(10)).expect("encodes");
    for (chunk, shard) in chunks.iter().zip(shards()) {
        assert_eq!(chunk[HASH..], shard[..]);
    }
}

#[test]
fn a_block_without_bytes_has_no_shard_bytes() {
    assert_eq!(coder(3, 2, 64).split_block(&[]), Ok(vec![Vec::new(); 5]));
}

#[test]
fn the_lost_data_shards_are_rebuilt_and_the_lost_parity_is_left() {
    let whole = shards();
    let mut lost = whole.clone();
    lost[0].clear();
    lost[4].clear();
    coder(3, 2, 64).rebuild_data(&mut lost).expect("two of five lost");
    assert_eq!(lost[..4], whole[..4]);
    assert!(lost[4].is_empty());
}

#[test]
fn every_lost_shard_is_rebuilt_by_a_full_rebuild() {
    let whole = shards();
    let mut lost = whole.clone();
    lost[1].clear();
    lost[3].clear();
    coder(3, 2, 64).rebuild_all(&mut lost).expect("two of five lost");
    assert_eq!(lost, whole);
}

#[test]
fn nothing_is_touched_when_nothing_that_was_asked_for_is_lost() {
    let whole = shards();
    let mut parity_lost = whole.clone();
    parity_lost[3].clear();
    coder(3, 2, 64).rebuild_data(&mut parity_lost).expect("the data is all there");
    assert!(parity_lost[3].is_empty());
    let mut complete = whole.clone();
    coder(3, 2, 64).rebuild_all(&mut complete).expect("nothing lost");
    assert_eq!(complete, whole);
}

#[test]
fn more_lost_shards_than_the_parity_count_are_not_rebuilt() {
    let mut lost = shards();
    for shard in &mut lost[..3] {
        shard.clear();
    }
    let refused = Err(ShardError::TooFewShards { sound: 2, needed: 3 });
    assert_eq!(coder(3, 2, 64).rebuild_all(&mut lost), refused);
    let mut without_parity = vec![vec![1, 2], Vec::new()];
    let refused = Err(ShardError::TooFewShards { sound: 1, needed: 2 });
    assert_eq!(coder(2, 0, 64).rebuild_data(&mut without_parity), refused);
}

#[test]
fn a_set_that_is_not_one_shard_for_every_position_is_not_rebuilt() {
    let mut whole = shards();
    let refused = Err(ShardError::Invalid("not one shard for every position"));
    assert_eq!(coder(3, 2, 64).rebuild_data(&mut whole[..4]), refused);
    let mut empty = vec![Vec::new(); 5];
    let refused = Err(ShardError::Invalid("no shard has any bytes"));
    assert_eq!(coder(3, 2, 64).rebuild_all(&mut empty), refused);
    whole[2].push(0);
    let refused = Err(ShardError::Invalid("shards of different lengths"));
    assert_eq!(coder(3, 2, 64).rebuild_all(&mut whole), refused);
}

#[test]
fn a_set_without_parity_splits_into_its_data_shards_only() {
    let shards = coder(2, 0, 64).split_block(&pattern(5)).expect("splits");
    assert_eq!(shards.len(), 2);
    assert_eq!(shards.concat()[..5], pattern(5)[..]);
}
