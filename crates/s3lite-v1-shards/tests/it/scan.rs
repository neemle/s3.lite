use crate::support::{HASH, coder, pattern};
use s3lite_ports::ports::shards::ShardCoder;
use s3lite_stored_model::{ScanDepth, ShardError, ShardSource, ShardState};

fn stored() -> (Box<dyn ShardCoder>, Vec<u8>) {
    let coder = coder(2, 1, 8);
    let files = coder.encode_part(&pattern(20)).expect("encodes");
    (coder, files[0].clone())
}

fn scanned(depth: ScanDepth, shard: ShardSource<'_>) -> ShardState {
    stored().0.scan(20, depth, shard).expect("a length in range")
}

#[test]
fn an_absent_shard_is_missing_at_every_depth() {
    for depth in [ScanDepth::Normal, ScanDepth::Deep] {
        assert_eq!(scanned(depth, ShardSource::Absent), ShardState::Missing);
    }
}

#[test]
fn a_normal_scan_of_a_drive_judges_the_size_alone() {
    let (coder, _) = stored();
    assert_eq!(scanned(ScanDepth::Normal, ShardSource::Drive(&[0; 10])), ShardState::Sound);
    assert_eq!(scanned(ScanDepth::Normal, ShardSource::Drive(&[0; 9])), ShardState::Short);
    assert_eq!(coder.check_size(20, 10), ShardState::Sound);
    assert_eq!(coder.check_size(20, 9), ShardState::Short);
}

#[test]
fn a_deep_scan_wants_the_exact_length_and_every_block() {
    let (_, file) = stored();
    let mut flipped = file.clone();
    flipped[72 + HASH] ^= 1;
    let longer = [file.as_slice(), &[0]].concat();
    let cases = [
        (&file[..], ShardState::Sound),
        (&file[..105], ShardState::Short),
        (&longer[..], ShardState::Damaged),
        (&flipped[..], ShardState::Damaged),
    ];
    for (bytes, state) in cases {
        assert_eq!(scanned(ScanDepth::Deep, ShardSource::Drive(bytes)), state);
        assert_eq!(scanned(ScanDepth::Normal, ShardSource::Memory(bytes)), state);
    }
}

#[test]
fn a_part_of_no_bytes_has_an_empty_sound_shard() {
    let (coder, _) = stored();
    assert_eq!(coder.scan(0, ScanDepth::Deep, ShardSource::Drive(&[])), Ok(ShardState::Sound));
}

#[test]
fn a_deep_scan_of_a_length_out_of_range_is_refused() {
    let refused = coder(1, 0, 1).scan(u64::MAX, ScanDepth::Deep, ShardSource::Drive(&[]));
    assert_eq!(refused, Err(ShardError::Invalid("length out of range")));
}
