use crate::support::{HASH, coder, in_memory, on_drives, pattern};
use s3lite_ports::ports::shards::ShardCoder;
use s3lite_stored_model::{ShardError, ShardSource, ShardState};
use std::ops::Range;

const SOUND: [ShardState; 3] = [ShardState::Sound; 3];

/// A part of 20 bytes in blocks of 8 over two data shards and one parity shard.
fn stored() -> (Box<dyn ShardCoder>, Vec<u8>, Vec<Vec<u8>>) {
    let coder = coder(2, 1, 8);
    let part = pattern(20);
    let files = coder.encode_part(&part).expect("encodes");
    (coder, part, files)
}

#[test]
fn a_part_and_each_range_of_it_come_back() {
    let (coder, part, files) = stored();
    let whole = coder.decode_part(20, &on_drives(&files)).expect("reads");
    assert_eq!((whole.data, whole.states), (part.clone(), SOUND.to_vec()));
    for (start, end) in [(0, 8), (5, 13), (8, 16), (19, 20), (3, 3), (20, 20)] {
        let read = coder.decode_range(20, start..end, &on_drives(&files)).expect("reads");
        assert_eq!(read.data, part[start as usize..end as usize], "{start}..{end}");
    }
}

#[test]
fn a_read_asks_of_a_drive_the_file_up_to_the_block_after_its_end() {
    let (coder, _, _) = stored();
    assert_eq!(coder.read_length(20, 0..0), Ok(36));
    assert_eq!(coder.read_length(20, 0..8), Ok(72));
    assert_eq!(coder.read_length(20, 0..20), Ok(106));
}

#[test]
fn a_range_outside_the_part_is_refused() {
    let (coder, _, files) = stored();
    let refused = ShardError::Invalid("range outside the part");
    for wanted in [Range { start: 5, end: 3 }, 0..21] {
        assert_eq!(coder.read_length(20, wanted.clone()), Err(refused));
        assert_eq!(coder.decode_range(20, wanted, &on_drives(&files)), Err(refused));
    }
}

#[test]
fn a_read_takes_one_source_per_shard() {
    let (coder, _, files) = stored();
    let refused = Err(ShardError::Invalid("one input per shard is needed"));
    assert_eq!(coder.decode_part(20, &on_drives(&files[..2])), refused);
}

#[test]
fn a_lost_shard_is_rebuilt_from_parity() {
    let (coder, part, files) = stored();
    let mut shards = on_drives(&files);
    shards[0] = ShardSource::Absent;
    let read = coder.decode_part(20, &shards).expect("rebuilds");
    assert_eq!(read.data, part);
    assert_eq!(read.states, [ShardState::Missing, ShardState::Sound, ShardState::Sound]);
}

#[test]
fn a_damaged_block_drops_its_shard_for_the_rest_of_the_read() {
    let (coder, part, mut files) = stored();
    files[1][36 + HASH] ^= 1;
    let read = coder.decode_part(20, &on_drives(&files)).expect("rebuilds");
    assert_eq!(read.data, part);
    assert_eq!(read.states, [ShardState::Sound, ShardState::Damaged, ShardState::Sound]);
    let before = coder.decode_range(20, 0..8, &on_drives(&files)).expect("reads");
    assert_eq!(before.states, SOUND);
}

#[test]
fn a_drive_shard_shorter_than_the_read_is_not_used_at_all() {
    let (coder, part, mut files) = stored();
    files[0].truncate(105);
    let read = coder.decode_part(20, &on_drives(&files)).expect("rebuilds");
    assert_eq!(read.data, part);
    assert_eq!(read.states, [ShardState::Short, ShardState::Sound, ShardState::Sound]);
}

#[test]
fn a_shard_in_memory_serves_the_blocks_it_holds_in_full() {
    let (coder, part, mut files) = stored();
    files[0].truncate(72);
    let first = coder.decode_range(20, 0..16, &in_memory(&files)).expect("reads");
    assert_eq!((first.data, first.states), (part[..16].to_vec(), SOUND.to_vec()));
    let whole = coder.decode_part(20, &in_memory(&files)).expect("rebuilds");
    assert_eq!(whole.data, part);
    assert_eq!(whole.states, [ShardState::Short, ShardState::Sound, ShardState::Sound]);
}

#[test]
fn a_read_that_runs_out_of_shards_fails() {
    let (coder, _, files) = stored();
    let mut shards = on_drives(&files);
    shards[0] = ShardSource::Absent;
    shards[2] = ShardSource::Absent;
    let refused = Err(ShardError::TooFewShards { sound: 1, needed: 2 });
    assert_eq!(coder.decode_part(20, &shards), refused);
}
