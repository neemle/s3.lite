//! What a full verification makes of damaged, truncated and older shard files.

use super::shard_support::{new_coder, old_coder, old_files, pattern};
use s3lite_stored_model::{ScanDepth, ShardSource, ShardState};

fn new_sound(file: &[u8], length: i64) -> bool {
    let state = new_coder(2, 2).scan(length as u64, ScanDepth::Deep, ShardSource::Drive(file));
    state == Ok(ShardState::Sound)
}

fn flipped(file: &[u8], at: usize) -> Vec<u8> {
    let mut damaged = file.to_vec();
    if let Some(byte) = damaged.get_mut(at) {
        *byte ^= 1;
    }
    damaged
}

/// The sound file first, then the ways it is damaged.
fn variants(file: &[u8]) -> Vec<Vec<u8>> {
    let end = file.len().saturating_sub(1);
    vec![
        file.to_vec(),
        file[..end].to_vec(),
        file[..file.len() / 2].to_vec(),
        [file, &[0]].concat(),
        flipped(file, 0),
        flipped(file, end),
        Vec::new(),
    ]
}

#[tokio::test]
async fn a_shard_file_is_sound_only_when_it_is_as_the_original_server_wrote_it() {
    for length in [0, 1, 64, 199] {
        let files = old_files(&old_coder(2, 2), &pattern(length)).await;
        for (case, file) in variants(&files[0]).iter().enumerate() {
            assert_eq!(new_sound(file, length as i64), *file == files[0], "length {length}, case {case}");
        }
    }
}

/// A shard file of the older whole-file hashes is not framed: the framed reader finds it damaged.
#[test]
fn a_shard_file_under_a_whole_file_hash_is_not_a_framed_file() {
    assert!(!new_sound(&pattern(100), 200));
}
