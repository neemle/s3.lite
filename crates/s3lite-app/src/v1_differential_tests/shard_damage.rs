//! What a full verification makes of damaged, truncated and older shard files.

use super::shard_support::{new_coder, old_coder, old_files, pattern};
use s3lite_stored_model::{ScanDepth, ShardSource, ShardState};
use s3lite_types::reloc::erasure::{BitrotStreamSpec, HIGHWAY_HASH256_S, SHA256, bitrot_verify};
use sha2::Digest;

/// The server's deep check of one shard file of a part of `length` bytes.
async fn old_sound(file: &[u8], length: i64) -> bool {
    let old = old_coder(2, 2);
    let spec = BitrotStreamSpec {
        want_size: file.len() as i64,
        part_size: old.shard_file_size(length).unwrap(),
        shard_size: old.shard_size().unwrap(),
        algo: HIGHWAY_HASH256_S,
    };
    let mut reader = file;
    bitrot_verify(&mut reader, spec, &[]).await.is_ok()
}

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
async fn both_judge_damaged_and_truncated_shard_files_alike() {
    for length in [0, 1, 64, 199] {
        let files = old_files(&old_coder(2, 2), &pattern(length)).await;
        for (case, file) in variants(&files[0]).iter().enumerate() {
            let old = old_sound(file, length as i64).await;
            assert_eq!(new_sound(file, length as i64), old, "length {length}, case {case}");
        }
    }
}

/// The older whole-file hashes are not this crate's: their reader has to stay.
#[tokio::test]
async fn a_shard_file_under_a_whole_file_hash_needs_the_older_reader() {
    let shard = pattern(100);
    let sum = sha2::Sha256::digest(&shard).to_vec();
    let spec = BitrotStreamSpec {
        want_size: shard.len() as i64,
        part_size: shard.len() as i64,
        shard_size: 32,
        algo: SHA256,
    };
    let mut reader = shard.as_slice();
    assert!(bitrot_verify(&mut reader, spec, &sum).await.is_ok());
    assert!(!new_sound(&shard, 200));
}
