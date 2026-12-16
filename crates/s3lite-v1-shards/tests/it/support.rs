use s3lite_ports::ports::shards::{ShardCoder, ShardFormat};
use s3lite_stored_model::{ShardGeometry, ShardSource};
use s3lite_v1_shards::V1Shards;

/// Bytes of a shard file taken by the hash in front of every block.
pub const HASH: usize = 32;

pub fn coder(data_shards: u8, parity_shards: u8, block_size: i64) -> Box<dyn ShardCoder> {
    let geometry = ShardGeometry { data_shards, parity_shards, block_size };
    V1Shards.coder(geometry).expect("valid geometry")
}

/// Bytes that differ from block to block and from shard to shard.
pub fn pattern(length: usize) -> Vec<u8> {
    (0..length).map(|i| (i * 7 + 3) as u8).collect()
}

pub fn on_drives(files: &[Vec<u8>]) -> Vec<ShardSource<'_>> {
    files.iter().map(|file| ShardSource::Drive(file)).collect()
}

pub fn in_memory(files: &[Vec<u8>]) -> Vec<ShardSource<'_>> {
    files.iter().map(|file| ShardSource::Memory(file)).collect()
}

pub fn present(chunks: &[Vec<u8>]) -> Vec<Option<&[u8]>> {
    chunks.iter().map(|chunk| Some(chunk.as_slice())).collect()
}
