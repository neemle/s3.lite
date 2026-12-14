use crate::V1Shards;
use s3lite_ports::ports::shards::{ShardCoder, ShardFormat};
use s3lite_stored_model::{ShardGeometry, ShardSource, ShardState};

pub const BLOCK: i64 = 1_048_576;

/// Bytes of a shard file taken by the hash in front of every block.
pub const HASH: usize = 32;

pub fn coder(data_shards: u8, parity_shards: u8, block_size: i64) -> Box<dyn ShardCoder> {
    let geometry = ShardGeometry {
        data_shards,
        parity_shards,
        block_size,
    };
    V1Shards.coder(geometry).expect("valid geometry")
}

/// Bytes that differ from block to block and from shard to shard.
pub fn pattern(length: usize) -> Vec<u8> {
    (0..length).map(|i| (i * 7 + i / 251) as u8).collect()
}

pub fn present(files: &[Vec<u8>]) -> Vec<Option<&[u8]>> {
    files.iter().map(|file| Some(file.as_slice())).collect()
}

pub fn on_drives(files: &[Vec<u8>]) -> Vec<ShardSource<'_>> {
    files.iter().map(|file| ShardSource::Drive(file)).collect()
}

pub fn in_memory(files: &[Vec<u8>]) -> Vec<ShardSource<'_>> {
    files.iter().map(|file| ShardSource::Memory(file)).collect()
}

/// The drive files without those whose bit is set in `lost`.
pub fn without(files: &[Vec<u8>], lost: u32) -> Vec<ShardSource<'_>> {
    let mut kept = on_drives(files);
    for (i, shard) in kept.iter_mut().enumerate() {
        if lost & (1 << i) != 0 {
            *shard = ShardSource::Absent;
        }
    }
    kept
}

/// The chunks of one block without those whose bit is set in `lost`.
pub fn chunks_without(chunks: &[Vec<u8>], lost: u32) -> Vec<Option<&[u8]>> {
    let mut kept = present(chunks);
    for (i, chunk) in kept.iter_mut().enumerate() {
        if lost & (1 << i) != 0 {
            *chunk = None;
        }
    }
    kept
}

pub fn all_sound(states: &[ShardState]) -> bool {
    states.iter().all(|state| *state == ShardState::Sound)
}
