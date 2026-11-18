//! PORT OF go-src/cmd/bitrot.go (255 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::logger;

pub use s3lite_types::reloc::erasure::{BITROT_ALGORITHMS, MAGIC_HIGHWAY_HASH256_KEY, bitrot_algorithm_from_string, BitrotHash, BitrotVerifier, new_bitrot_verifier};


/// One shard file being written during an erasure encode or heal: bitrot hashes inline in the stream (`Streaming`,
/// HighwayHash256S) or one hash over the whole file (`Whole`, the other algorithms).
pub enum ShardWriter {
    Streaming(StreamingBitrotWriter),
    Whole(WholeBitrotWriter),
}

impl ShardWriter {
    pub async fn write(&mut self, p: &[u8]) -> Result<usize> {
        match self {
            ShardWriter::Streaming(w) => w.write_from(p).await,
            ShardWriter::Whole(w) => w.write_from(p).await,
        }
    }

    pub async fn close(&mut self) -> Result<()> {
        match self {
            ShardWriter::Streaming(w) => w.close().await,
            ShardWriter::Whole(w) => w.close().await,
        }
    }

    /// The hash of the whole file for whole-file bitrot, `None` for streaming bitrot.
    pub(crate) fn whole_sum(&mut self) -> Option<Vec<u8>> {
        match self {
            ShardWriter::Whole(w) => Some(w.hash.sum(&[])),
            ShardWriter::Streaming(_) => None,
        }
    }
}

/// Random access to one shard file (bitrot verified). `read_at` may return fewer bytes than asked (`Ok(0)` at or
/// after the end), like `FileExt::read_at`.
#[async_trait::async_trait]
pub trait ReadAt: Send {
    async fn read_at(&mut self, buffer: &mut [u8], offset: i64) -> Result<usize>;

    /// Releases the underlying stream; reading afterwards reopens it.
    async fn close(&mut self) {}
}

// ShardIo is what a streaming shard writer needs from the engine: the per-call drive operation timeout
// (`globalDriveConfig.GetMaxTimeout()`) and the pool its ring buffer is taken from and returned to (`globalBytePoolCap`).
#[derive(Clone)]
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

pub fn new_bitrot_writer(disk: Arc<dyn StorageAPI>, origvolume: &str, volume: &str, file_path: &str, length: i64, algo: BitrotAlgorithm, shard_size: i64, io: ShardIo) -> ShardWriter {
    if algo == HIGHWAY_HASH256_S {
        let file = ShardFileSpec { origvolume, volume, file_path, length, algo, shard_size };
        return ShardWriter::Streaming(new_streaming_bitrot_writer(disk, &file, io));
    }
    ShardWriter::Whole(new_whole_bitrot_writer(disk, volume, file_path, algo, shard_size))
}

pub fn new_bitrot_reader(disk: Arc<dyn StorageAPI>, data: Vec<u8>, bucket: &str, file_path: &str, till_offset: i64, algo: BitrotAlgorithm, sum: Vec<u8>, shard_size: i64) -> Box<dyn ReadAt> {
    if algo == HIGHWAY_HASH256_S {
        let file = ShardReadSpec { volume: bucket, file_path, till_offset, algo, shard_size };
        return Box::new(new_streaming_bitrot_reader(disk, data, &file));
    }
    Box::new(new_whole_bitrot_reader(disk, bucket, file_path, BitrotVerifier { algorithm: algo, sum }, till_offset))
}

// Close all the readers.
pub async fn close_bitrot_readers(rs: &mut [Option<Box<dyn ReadAt>>]) {
    for r in rs.iter_mut().flatten() {
        r.close().await;
    }
}

// Close all the writers.
pub async fn close_bitrot_writers(ws: &mut [Option<ShardWriter>]) -> Vec<Option<Error>> {
    let mut errs: Vec<Option<Error>> = Vec::with_capacity(ws.len());
    for _ in 0..ws.len() {
        errs.push(None);
    }
    for (i, w) in ws.iter_mut().enumerate() {
        let Some(w) = w else {
            errs[i] = Some(StorageError::DiskNotFound.into());
            continue;
        };
        errs[i] = w.close().await.err();
    }
    errs
}

// Returns hash sum for whole-bitrot, nil for streaming-bitrot.
pub fn bitrot_writer_sum(w: &mut ShardWriter) -> Option<Vec<u8>> {
    w.whole_sum()
}

// bitrotShardFileSize / bitrotVerify moved down into s3lite-types (reloc::erasure): the local drive verifies parts with them.
pub use s3lite_types::reloc::erasure::{bitrot_shard_file_size, bitrot_verify, BitrotStreamSpec};

// The chained hash of the self test: each round hashes everything the previous rounds produced.
fn bitrot_self_test_sum(algorithm: BitrotAlgorithm) -> Vec<u8> {
    let mut hash = algorithm.new();
    let mut message: Vec<u8> = Vec::with_capacity(hash.size() * hash.block_size());
    let mut sum: Vec<u8> = Vec::with_capacity(hash.size());
    let mut i = 0;
    while i < hash.size() * hash.block_size() {
        let _ = hash.write_from(&message); // Go ignores the returned error
        sum = hash.sum(&sum[..0]);
        message.extend_from_slice(&sum);
        hash.reset();
        i += hash.size();
    }
    sum
}

// bitrotSelfTest performs a self-test to ensure that bitrot
// algorithms compute correct checksums. If any algorithm
// produces an incorrect checksum it fails with a hard error.
//
// bitrotSelfTest tries to catch any issue in the bitrot implementation
// early instead of silently corrupting data.
pub fn bitrot_self_test() {
    let mut checksums: HashMap<BitrotAlgorithm, &'static str> = HashMap::new();
    checksums.insert(SHA256, "a7677ff19e0182e4d52e3a3db727804abc82a5818749336369552e54b838b004");
    checksums.insert(BLAKE2B512, "e519b7d84b1c3c917985f544773a35cf265dcab10948be3550320d156bab612124a5ae2ae5a8c73c0eea360f68b0e28136f26e858756dbfe7375a7389f26c669");
    checksums.insert(HIGHWAY_HASH256, "39c0407ed3f01b18d22c85db4aeff11e060ca5f43131b0126731ca197cd42313");
    checksums.insert(HIGHWAY_HASH256_S, "39c0407ed3f01b18d22c85db4aeff11e060ca5f43131b0126731ca197cd42313");
    for algorithm in BITROT_ALGORITHMS.keys() {
        let algorithm = *algorithm;
        if !algorithm.available() {
            continue;
        }

        let checksum = match hex::decode(checksums[&algorithm]) {
            Ok(c) => c,
            Err(err) => {
                logger::log_fatal(anyhow::Error::new(SelfTestError::Failure), format!("bitrot: failed to decode {} checksum {} for selftest: {}", algorithm, checksums[&algorithm], err), &[]);
                return;
            }
        };
        let sum = bitrot_self_test_sum(algorithm);
        if sum != checksum {
            logger::log_fatal(anyhow::Error::new(SelfTestError::Failure), format!("bitrot: {} selftest checksum mismatch: got {} - want {}", algorithm, hex::encode(&sum), hex::encode(&checksum)), &[]);
        }
    }
}
