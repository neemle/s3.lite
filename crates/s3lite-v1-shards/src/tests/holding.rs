//! Ranged reads, and how shards on drives and shards in memory differ when short.

use super::support::{coder, in_memory, on_drives, pattern, without};
use ShardState::{Short, Sound};
use s3lite_ports::ports::shards::ShardCoder;
use s3lite_stored_model::{ShardError, ShardState};

/// Blocks of 24 bytes: two whole ones and one of 5; shard files of 114 bytes with chunks at 0, 40 and 80.
const PART: u64 = 53;

fn encoded() -> (Box<dyn ShardCoder>, Vec<u8>, Vec<Vec<u8>>) {
    let coder = coder(3, 2, 24);
    let part = pattern(PART as usize);
    let files = coder.encode_part(&part).expect("encodes");
    (coder, part, files)
}

fn cut(files: &[Vec<u8>], shards: &[usize], length: usize) -> Vec<Vec<u8>> {
    let mut files = files.to_vec();
    for shard in shards {
        files[*shard].truncate(length);
    }
    files
}

#[test]
fn a_range_needs_the_blocks_it_covers_and_one_more_when_it_ends_on_a_boundary() {
    let coder = coder(3, 2, 24);
    let expected = [
        (0, 1, 40),
        (0, 23, 40),
        (0, 24, 80),
        (24, 25, 80),
        (0, 47, 80),
        (0, 48, 114),
        (0, 53, 114),
    ];
    for (from, to, length) in expected {
        assert_eq!(coder.read_length(PART, from..to), Ok(length), "{from}..{to}");
    }
    assert_eq!(coder.read_length(0, 0..0), Ok(0));
}

#[test]
fn a_range_needs_the_same_blocks_of_shard_data_without_the_hashes() {
    let coder = coder(3, 2, 24);
    let expected = [(0, 1, 8), (0, 23, 8), (0, 24, 16), (24, 25, 16), (0, 47, 16), (0, 48, 18), (0, 53, 18)];
    for (from, to, length) in expected {
        assert_eq!(coder.read_data_length(PART, from..to), Ok(length), "{from}..{to}");
    }
    assert_eq!(coder.read_data_length(0, 0..0), Ok(0));
    let refused = Err(ShardError::Invalid("range outside the part"));
    for (from, to) in [(0, 54), (54, 54), (5, 4)] {
        assert_eq!(coder.read_data_length(PART, from..to), refused, "{from}..{to}");
    }
}

#[test]
fn a_range_reads_its_bytes() {
    let (coder, part, files) = encoded();
    for (from, to) in [
        (0, 0),
        (7, 7),
        (0, 1),
        (5, 24),
        (23, 25),
        (24, 48),
        (47, 53),
        (53, 53),
        (0, 53),
    ] {
        let decoded = coder
            .decode_range(PART, from..to, &without(&files, 0b00011))
            .expect("rebuilds");
        assert_eq!(decoded.data, part[from as usize..to as usize], "{from}..{to}");
    }
}

#[test]
fn a_range_reads_only_the_blocks_it_covers() {
    let (coder, part, mut files) = encoded();
    for file in files.iter_mut().take(3) {
        file[32] ^= 1;
    }
    let decoded = coder.decode_range(PART, 24..53, &on_drives(&files)).expect("reads");
    assert_eq!(decoded.data, part[24..]);
    assert_eq!(decoded.states, [Sound; 5]);
}

#[test]
fn a_range_outside_the_part_is_refused() {
    let (coder, _, files) = encoded();
    let refused = ShardError::Invalid("range outside the part");
    for (from, to) in [(0, 54), (54, 54), (5, 4)] {
        assert_eq!(coder.read_length(PART, from..to), Err(refused));
        assert_eq!(coder.decode_range(PART, from..to, &on_drives(&files)), Err(refused));
    }
}

#[test]
fn a_range_no_shard_file_can_cover_is_refused() {
    let coder = coder(1, 0, 1);
    let refused = Err(ShardError::Invalid("length out of range"));
    assert_eq!(coder.read_length(u64::MAX, 0..u64::MAX), refused);
}

#[test]
fn a_drive_shard_shorter_than_the_read_needs_is_not_used_at_all() {
    let (coder, part, files) = encoded();
    for length in [0, 1, 40, 80, 113] {
        let decoded = coder
            .decode_part(PART, &on_drives(&cut(&files, &[0, 1], length)))
            .expect("rebuilds");
        assert_eq!(decoded.data, part, "{length}");
        assert_eq!(decoded.states, [Short, Short, Sound, Sound, Sound], "{length}");
    }
    let refused = coder.decode_part(PART, &on_drives(&cut(&files, &[0, 1, 2], 113)));
    assert_eq!(refused, Err(ShardError::TooFewShards { sound: 2, needed: 3 }));
    let first_block = coder.decode_range(PART, 0..24, &on_drives(&cut(&files, &[0, 1, 2], 79)));
    assert_eq!(first_block, Err(ShardError::TooFewShards { sound: 2, needed: 3 }));
}

#[test]
fn a_drive_shard_short_only_past_what_the_read_needs_is_used() {
    let (coder, part, files) = encoded();
    let decoded = coder
        .decode_range(PART, 0..23, &on_drives(&cut(&files, &[0, 1, 2], 40)))
        .expect("reads");
    assert_eq!(decoded.data, part[..23]);
    assert_eq!(decoded.states, [Sound; 5]);
}

#[test]
fn a_shard_in_memory_serves_the_blocks_it_holds_in_full() {
    let (coder, part, files) = encoded();
    let held = cut(&files, &[0, 1, 2], 79);
    let decoded = coder.decode_range(PART, 0..24, &in_memory(&held)).expect("reads");
    assert_eq!(decoded.data, part[..24]);
    assert_eq!(decoded.states, [Sound; 5]);
    let mut held = cut(&files, &[0], 40);
    held[1].truncate(113);
    let decoded = coder.decode_part(PART, &in_memory(&held)).expect("rebuilds");
    assert_eq!(decoded.data, part);
    assert_eq!(decoded.states, [Short, Short, Sound, Sound, Sound]);
}
