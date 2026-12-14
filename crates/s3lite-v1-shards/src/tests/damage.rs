//! Missing, short and damaged shards.

use super::support::{HASH, chunks_without, coder, in_memory, on_drives, pattern, present, without};
use ShardState::{Damaged, Missing, Short, Sound};

/// Shard files of `PART` hold their three chunks from these offsets.
const BLOCKS: [usize; 3] = [0, 40, 80];
use s3lite_ports::ports::shards::ShardCoder;
use s3lite_stored_model::{DecodedShards, ShardError, ShardSource, ShardState};

/// Two whole blocks of 8 bytes a shard and one of 2.
const PART: usize = 2 * 24 + 5;

fn encoded() -> (Box<dyn ShardCoder>, Vec<u8>, Vec<Vec<u8>>) {
    let coder = coder(3, 2, 24);
    let part = pattern(PART);
    let files = coder.encode_part(&part).expect("encodes");
    (coder, part, files)
}

fn decode(coder: &dyn ShardCoder, files: &[Vec<u8>]) -> Result<DecodedShards, ShardError> {
    coder.decode_part(PART as u64, &on_drives(files))
}

fn too_few(sound: usize) -> Result<DecodedShards, ShardError> {
    Err(ShardError::TooFewShards { sound, needed: 3 })
}

#[test]
fn missing_shards_are_named() {
    let (coder, part, files) = encoded();
    let decoded = coder
        .decode_part(PART as u64, &without(&files, 0b01001))
        .expect("rebuilds");
    assert_eq!(decoded.data, part);
    assert_eq!(decoded.states, [Missing, Sound, Sound, Missing, Sound]);
    assert_eq!(coder.decode_part(PART as u64, &without(&files, 0b11100)), too_few(2));
}

#[test]
fn a_block_short_of_shards_fails_the_part() {
    let (coder, _, mut files) = encoded();
    for file in files.iter_mut().take(3) {
        file.truncate(file.len() - 1);
    }
    assert_eq!(decode(coder.as_ref(), &files), too_few(2));
}

#[test]
fn a_changed_byte_in_a_hash_or_in_data_is_detected() {
    let (coder, part, files) = encoded();
    for position in [0, HASH - 1, HASH, HASH + 7, 40, files[0].len() - 1] {
        let mut changed = files.clone();
        changed[1][position] ^= 1;
        let decoded = decode(coder.as_ref(), &changed).expect("rebuilds");
        assert_eq!(decoded.data, part, "{position}");
        assert_eq!(decoded.states, [Sound, Damaged, Sound, Sound, Sound], "{position}");
    }
}

#[test]
fn damage_in_different_blocks_of_every_shard_fails_the_part() {
    let (coder, _, mut files) = encoded();
    for (shard, block) in [(0, 0), (1, 0), (2, 1), (3, 1), (4, 2)] {
        files[shard][BLOCKS[block]] ^= 0x80;
    }
    assert_eq!(decode(coder.as_ref(), &files), too_few(1));
}

#[test]
fn damage_in_different_blocks_within_the_parity_is_repaired() {
    let (coder, part, mut files) = encoded();
    files[0][BLOCKS[0]] ^= 1;
    files[1][BLOCKS[1]] ^= 1;
    let decoded = decode(coder.as_ref(), &files).expect("rebuilds");
    assert_eq!(decoded.data, part);
    assert_eq!(decoded.states, [Damaged, Damaged, Sound, Sound, Sound]);
}

#[test]
fn a_shard_that_failed_is_not_read_again() {
    let (coder, _, mut files) = encoded();
    files[0][BLOCKS[0]] ^= 1;
    files[1][BLOCKS[1]] ^= 1;
    files[2][BLOCKS[1]] ^= 1;
    // shard 0 holds the second block intact, but it failed in the first
    assert_eq!(decode(coder.as_ref(), &files), too_few(2));
}

#[test]
fn a_parity_shard_not_yet_needed_is_not_judged_and_stays_in_use() {
    let (coder, part, mut files) = encoded();
    files[4][BLOCKS[0]] ^= 1;
    files[0][BLOCKS[1]] ^= 1;
    files[1][BLOCKS[2]] ^= 1;
    let decoded = decode(coder.as_ref(), &files).expect("rebuilds");
    assert_eq!(decoded.data, part);
    assert_eq!(decoded.states, [Damaged, Damaged, Sound, Sound, Sound]);
}

#[test]
fn more_damage_than_parity_in_one_block_fails_the_part() {
    let (coder, _, mut files) = encoded();
    for file in files.iter_mut().take(3) {
        file[40 + HASH] ^= 1;
    }
    assert_eq!(decode(coder.as_ref(), &files), too_few(2));
}

#[test]
fn bytes_past_the_expected_end_are_not_read() {
    let (coder, part, mut files) = encoded();
    files[0].push(0);
    let decoded = decode(coder.as_ref(), &files).expect("reads");
    assert_eq!(decoded.data, part);
    assert_eq!(decoded.states, [Sound; 5]);
}

#[test]
fn without_parity_any_loss_fails() {
    let coder = coder(2, 0, 24);
    let mut files = coder.encode_part(&pattern(10)).expect("encodes");
    let needed = |sound| Err(ShardError::TooFewShards { sound, needed: 2 });
    assert_eq!(coder.decode_part(10, &without(&files, 0b10)), needed(1));
    files[0][HASH] ^= 1;
    assert_eq!(coder.decode_part(10, &on_drives(&files)), needed(1));
}

#[test]
fn a_length_far_past_the_files_fails_where_they_end_without_allocating_it() {
    let (coder, _, files) = encoded();
    let refused = coder.decode_part(u64::MAX / 64, &in_memory(&files));
    assert!(
        matches!(refused, Err(ShardError::TooFewShards { needed: 3, .. })),
        "{refused:?}"
    );
}

#[test]
fn a_chunk_of_one_block_is_judged_by_its_length_and_hash() {
    let coder = coder(2, 2, 24);
    let block = pattern(10);
    let mut chunks = coder.encode_block(&block).expect("encodes");
    chunks[0].pop();
    chunks[1].push(0);
    let decoded = coder.decode_block(10, &present(&chunks)).expect("rebuilds");
    assert_eq!(decoded.data, block);
    assert_eq!(decoded.states, [Short, Damaged, Sound, Sound]);
    let refused = coder.decode_block(10, &chunks_without(&chunks, 0b0100));
    assert_eq!(refused, Err(ShardError::TooFewShards { sound: 1, needed: 2 }));
}

#[test]
fn a_length_no_shard_file_can_have_is_refused_before_reading() {
    let coder = coder(1, 0, 1);
    let refused = coder.decode_part(u64::MAX, &[ShardSource::Absent]);
    assert_eq!(refused, Err(ShardError::Invalid("length out of range")));
}

#[test]
fn a_block_of_no_bytes_takes_only_empty_chunks() {
    let coder = coder(2, 1, 24);
    let decoded = coder
        .decode_block(0, &[Some(&[]), Some(&[7]), None])
        .expect("nothing to read");
    assert!(decoded.data.is_empty());
    assert_eq!(decoded.states, [Sound, Damaged, Missing]);
}

#[test]
fn a_short_file_with_a_damaged_block_stays_short() {
    let (coder, part, mut files) = encoded();
    files[0].pop();
    files[0][HASH] ^= 1;
    let decoded = decode(coder.as_ref(), &files).expect("rebuilds");
    assert_eq!(decoded.data, part);
    assert_eq!(decoded.states, [Short, Sound, Sound, Sound, Sound]);
}
