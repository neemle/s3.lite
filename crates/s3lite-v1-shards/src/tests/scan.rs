//! The verification a heal scan applies, which is not the one of a read.

use super::support::{coder, pattern};
use ScanDepth::{Deep, Normal};
use ShardState::{Damaged, Missing, Short, Sound};
use s3lite_ports::ports::shards::ShardCoder;
use s3lite_stored_model::{ScanDepth, ShardError, ShardSource, ShardState};

/// Blocks of 24 bytes: a shard file of 114 bytes, 18 of them shard data.
const PART: u64 = 53;

fn shard() -> (Box<dyn ShardCoder>, Vec<u8>) {
    let coder = coder(3, 2, 24);
    let files = coder.encode_part(&pattern(PART as usize)).expect("encodes");
    (coder, files[4].clone())
}

#[test]
fn a_normal_scan_wants_a_drive_shard_no_shorter_than_its_data() {
    let (coder, mut file) = shard();
    for (length, state) in [
        (0, Short),
        (17, Short),
        (18, Sound),
        (113, Sound),
        (114, Sound),
        (500, Sound),
    ] {
        file.resize(length, 0);
        assert_eq!(coder.check_size(PART, length as u64), state, "{length}");
        assert_eq!(
            coder.scan(PART, Normal, ShardSource::Drive(&file)),
            Ok(state),
            "{length}"
        );
    }
}

fn on_drive(file: &[u8]) -> ShardSource<'_> {
    ShardSource::Drive(file)
}

fn held(file: &[u8]) -> ShardSource<'_> {
    ShardSource::Memory(file)
}

/// The states of full verification: the exact length, then every block.
fn verified(coder: &dyn ShardCoder, depth: ScanDepth, source: fn(&[u8]) -> ShardSource<'_>, file: &[u8]) {
    let scan = |file: &[u8]| coder.scan(PART, depth, source(file));
    assert_eq!(scan(file), Ok(Sound));
    assert_eq!(scan(&file[..113]), Ok(Short));
    assert_eq!(scan(&file[..18]), Ok(Short));
    assert_eq!(scan(&[file, &[0]].concat()), Ok(Damaged));
    for position in [0, 32, 40, 80, 113] {
        let mut changed = file.to_vec();
        changed[position] ^= 1;
        assert_eq!(scan(&changed), Ok(Damaged), "{position}");
    }
}

#[test]
fn a_deep_scan_wants_the_exact_length_and_every_hash() {
    let (coder, file) = shard();
    verified(coder.as_ref(), Deep, on_drive, &file);
}

#[test]
fn a_shard_in_memory_is_verified_in_full_by_every_scan() {
    let (coder, file) = shard();
    for depth in [Normal, Deep] {
        verified(coder.as_ref(), depth, held, &file);
    }
}

#[test]
fn an_absent_shard_is_missing() {
    let (coder, _) = shard();
    for depth in [Normal, Deep] {
        assert_eq!(coder.scan(PART, depth, ShardSource::Absent), Ok(Missing));
    }
}

#[test]
fn the_shard_of_an_empty_part_is_empty() {
    let coder = coder(2, 2, 24);
    assert_eq!(coder.scan(0, Deep, ShardSource::Drive(&[])), Ok(Sound));
    assert_eq!(coder.scan(0, Deep, ShardSource::Drive(&[0])), Ok(Damaged));
    assert_eq!(coder.check_size(0, 0), Sound);
}

#[test]
fn a_scan_of_a_length_no_shard_file_can_have_is_refused() {
    let coder = coder(1, 0, 1);
    let refused = Err(ShardError::Invalid("length out of range"));
    assert_eq!(coder.scan(u64::MAX, Deep, ShardSource::Drive(&[])), refused);
}
