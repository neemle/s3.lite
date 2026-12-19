#![warn(unused_must_use)]
use crate::cmd::bitrot_streaming::{ShardReadSpec, ShardWriter, new_streaming_bitrot_reader, shard_framing};
use crate::cmd::bitrot_whole::new_whole_bitrot_reader;
use crate::cmd::erasure_coding::default_byte_pool;
use s3lite_ports::ports::shards::{ShardCoder, ShardFormat};
use s3lite_stored_model::WholeFileDigest;
use s3lite_v1_shards::V1Shards;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::reloc::erasure::{BLAKE2B512, BitrotAlgorithm, HIGHWAY_HASH256, HIGHWAY_HASH256_S, SHA256};
use anyhow::bail;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::time::Duration;

pub use s3lite_types::reloc::erasure::{bitrot_algorithm_from_string, BitrotVerifier, new_bitrot_verifier};

/// Random access to one shard file (bitrot verified). `read_at` may return fewer bytes than asked (`Ok(0)` at or
/// after the end), like `FileExt::read_at`.
#[async_trait::async_trait]
pub trait ReadAt: Send {
    async fn read_at(&mut self, buffer: &mut [u8], offset: i64) -> Result<usize>;

    /// Releases the underlying stream; reading afterwards reopens it.
    async fn close(&mut self);
}

// ShardIo is what a streaming shard writer needs from the engine: the per-call drive operation timeout
// (`globalDriveConfig.GetMaxTimeout()`) and the pool its ring buffer is taken from and returned to (`globalBytePoolCap`).
pub struct ShardIo {
    pub drive_timeout: Duration,
    pub pool: Arc<crate::internal::bpool::BytePoolCap>,
}

impl ShardIo {
    // standalone is the library / test form: the default pool of `NewErasure`.
    pub fn standalone(drive_timeout: Duration) -> Self {
        ShardIo { drive_timeout, pool: default_byte_pool() }
    }
}

/// `data` is the inline content of the shard file when the drive holds none; `sum` the expected hash of the whole file
/// for whole-file bitrot (unused by streaming bitrot).
pub fn new_bitrot_reader(disk: Arc<dyn StorageAPI>, data: Vec<u8>, file: &ShardReadSpec, sum: Vec<u8>) -> Box<dyn ReadAt> {
    if file.algo == HIGHWAY_HASH256_S {
        return Box::new(new_streaming_bitrot_reader(disk, data, file));
    }
    Box::new(new_whole_bitrot_reader(disk, file.volume, file.file_path, BitrotVerifier { algorithm: file.algo, sum }, file.till_offset))
}

// Close all the readers.
pub async fn close_bitrot_readers(readers: &mut [Option<Box<dyn ReadAt>>]) {
    for reader in readers.iter_mut().flatten() {
        reader.close().await;
    }
}

// Close all the writers: the error of every slot, `DiskNotFound` for an empty one.
pub async fn close_bitrot_writers(writers: &mut [Option<ShardWriter>]) -> Vec<Option<Error>> {
    let mut errs: Vec<Option<Error>> = Vec::with_capacity(writers.len());
    for writer in writers.iter_mut() {
        errs.push(match writer {
            Some(writer) => writer.close().await.err(),
            None => Some(StorageError::DiskNotFound.into()),
        });
    }
    errs
}

// bitrotShardFileSize / bitrotVerify moved down into s3lite-types (reloc::erasure): the local drive verifies parts with them.
pub use s3lite_types::reloc::erasure::bitrot_shard_file_size;

// The chained hash of the self test: each round hashes everything the previous rounds produced. The streaming algorithm
// is tested through the hash the shard writers put in their files.
fn bitrot_self_test_sum(algorithm: BitrotAlgorithm) -> Vec<u8> {
    if algorithm == HIGHWAY_HASH256_S {
        // a refused framing leaves no sum, which the table reports as a mismatch
        return shard_framing(1).iter().flat_map(|framing| framing_self_test_sum(framing.as_ref())).collect();
    }
    let (which, block_size) = match algorithm {
        SHA256 => (WholeFileDigest::Sha256, 64),
        BLAKE2B512 => (WholeFileDigest::Blake2b512, 128),
        _ => (WholeFileDigest::HighwayHash256, 32),
    };
    let mut hash = V1Shards.digest(which);
    let size = hash.sum().len();
    let mut message: Vec<u8> = Vec::with_capacity(size * block_size);
    let mut sum: Vec<u8> = Vec::with_capacity(size);
    let mut hashed = 0;
    while hashed < size * block_size {
        hash.update(&message);
        sum = hash.sum();
        message.extend_from_slice(&sum);
        hash.reset();
        hashed += size;
    }
    sum
}

// The same chain over the hash of the shard framing: 32 rounds of 32 bytes.
fn framing_self_test_sum(framing: &dyn ShardCoder) -> Vec<u8> {
    let mut message = Vec::with_capacity(1024);
    let mut sum = [0; 32];
    for _ in 0..32 {
        sum = framing.chunk_hash(&message);
        message.extend_from_slice(&sum);
    }
    sum.to_vec()
}

// The checksum every algorithm must produce in the self test.
const BITROT_SELF_TEST_SUMS: [(BitrotAlgorithm, &str); 4] = [
    (SHA256, "a7677ff19e0182e4d52e3a3db727804abc82a5818749336369552e54b838b004"),
    (BLAKE2B512, "e519b7d84b1c3c917985f544773a35cf265dcab10948be3550320d156bab612124a5ae2ae5a8c73c0eea360f68b0e28136f26e858756dbfe7375a7389f26c669"),
    (HIGHWAY_HASH256, "39c0407ed3f01b18d22c85db4aeff11e060ca5f43131b0126731ca197cd42313"),
    (HIGHWAY_HASH256_S, "39c0407ed3f01b18d22c85db4aeff11e060ca5f43131b0126731ca197cd42313"),
];

/// bitrotSelfTest performs a self-test to ensure that bitrot algorithms compute correct checksums. A wrong checksum
/// is an error: the caller refuses to start, instead of silently corrupting data later.
pub fn bitrot_self_test() -> Result<()> {
    check_bitrot_sums(&BITROT_SELF_TEST_SUMS)
}

// Every `(algorithm, hex checksum)` of the table must match what the algorithm computes.
fn check_bitrot_sums(expected: &[(BitrotAlgorithm, &str)]) -> Result<()> {
    for (algorithm, checksum) in expected {
        let Ok(want) = hex::decode(checksum) else {
            bail!("bitrot: failed to decode {algorithm} checksum {checksum} for selftest");
        };
        let got = bitrot_self_test_sum(*algorithm);
        if got != want {
            bail!("bitrot: {algorithm} selftest checksum mismatch: got {} - want {}", hex::encode(&got), hex::encode(&want));
        }
    }
    Ok(())
}

#[cfg(test)]
mod drive_io_tests;

#[cfg(test)]
mod tests;
