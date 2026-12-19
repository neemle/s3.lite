//! The two coders of one geometry and the shard files each of them makes.

use s3lite_ctx::Ctx;
use s3lite_erasure::cmd::{Erasure, new_erasure, new_streaming_bitrot_writer_buffer};
use s3lite_ports::ports::shards::{ShardCoder, ShardFormat};
use s3lite_stored_model::ShardGeometry;
use s3lite_v1_shards::V1Shards;
use std::sync::{Arc, Mutex};

/// A block size small enough to damage every part of a shard file.
pub const BLOCK: i64 = 64;

pub fn old_coder(data_shards: u8, parity_shards: u8) -> Erasure {
    let counts = (usize::from(data_shards), usize::from(parity_shards));
    new_erasure(&Ctx::background(), counts.0, counts.1, BLOCK).unwrap()
}

pub fn new_coder(data_shards: u8, parity_shards: u8) -> Box<dyn ShardCoder> {
    let geometry = ShardGeometry {
        data_shards,
        parity_shards,
        block_size: BLOCK,
    };
    V1Shards.coder(geometry).unwrap()
}

/// Bytes that differ from block to block and from shard to shard.
pub fn pattern(length: usize) -> Vec<u8> {
    (0..length).map(|i| (i * 7 + i / 251) as u8).collect()
}

/// The shard files the server writes for a part: block by block through its streaming bitrot writers.
pub async fn old_files(erasure: &Erasure, part: &[u8]) -> Vec<Vec<u8>> {
    let total = erasure.data_blocks + erasure.parity_blocks;
    let buffers: Vec<Arc<Mutex<Vec<u8>>>> = (0..total).map(|_| Arc::default()).collect();
    let writer = |buffer: &Arc<Mutex<Vec<u8>>>| {
        new_streaming_bitrot_writer_buffer(buffer.clone(), erasure.shard_size().unwrap())
    };
    let mut writers: Vec<_> = buffers.iter().map(writer).collect();
    for block in part.chunks(BLOCK as usize) {
        let shards = erasure.encode_data(&Ctx::background(), block).unwrap();
        for (writer, shard) in writers.iter_mut().zip(&shards) {
            writer.write(shard).await.unwrap();
        }
    }
    buffers.iter().map(|buffer| buffer.lock().unwrap().clone()).collect()
}
