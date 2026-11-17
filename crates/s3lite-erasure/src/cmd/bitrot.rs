//! PORT OF go-src/cmd/bitrot.go (255 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use std::sync::LazyLock;
use digest::DynDigest;
use crate::internal::hash::sha256;
use crate::internal::ioutil as xioutil;
use crate::internal::logger;

pub use s3lite_types::reloc::erasure::{bitrotAlgorithms, magicHighwayHash256Key, BitrotAlgorithmFromString, BitrotHash, BitrotVerifier, NewBitrotVerifier};


/// One shard file being written during an erasure encode or heal: bitrot hashes inline in the stream (`Streaming`,
/// HighwayHash256S) or one hash over the whole file (`Whole`, the other algorithms).
pub enum ShardWriter {
    Streaming(streamingBitrotWriter),
    Whole(wholeBitrotWriter),
}

impl ShardWriter {
    pub async fn write(&mut self, p: &[u8]) -> Result<usize> {
        match self {
            ShardWriter::Streaming(w) => w.Write(p).await,
            ShardWriter::Whole(w) => w.Write(p).await,
        }
    }

    pub async fn close(&mut self) -> Result<()> {
        match self {
            ShardWriter::Streaming(w) => w.Close().await,
            ShardWriter::Whole(w) => w.Close().await,
        }
    }

    /// The hash of the whole file for whole-file bitrot, `None` for streaming bitrot.
    pub fn whole_sum(&mut self) -> Option<Vec<u8>> {
        match self {
            ShardWriter::Whole(w) => Some(w.Hash.Sum(&[])),
            ShardWriter::Streaming(_) => None,
        }
    }
}

/// Random access to one shard file (bitrot verified). `read_at` may return fewer bytes than asked (`Ok(0)` at or
/// after the end), like `FileExt::read_at`.
#[async_trait::async_trait]
pub trait ReadAt: Send {
    async fn read_at(&mut self, buf: &mut [u8], offset: i64) -> Result<usize>;

    /// Releases the underlying stream; reading afterwards reopens it.
    async fn close(&mut self) {}
}

// ShardIo is what a streaming shard writer needs from the engine: the per-call drive operation timeout
// (`globalDriveConfig.GetMaxTimeout()`) and the pool its ring buffer is taken from and returned to (`globalBytePoolCap`).
#[derive(Clone)]
pub struct ShardIo {
    pub driveTimeout: Duration,
    pub pool: Arc<crate::internal::bpool::BytePoolCap>,
}

impl ShardIo {
    // standalone is the library / test form: the default pool of `NewErasure`.
    pub fn standalone(driveTimeout: Duration) -> Self {
        ShardIo { driveTimeout, pool: defaultBytePool() }
    }
}

pub fn newBitrotWriter(disk: Arc<dyn StorageAPI>, origvolume: &str, volume: &str, filePath: &str, length: i64, algo: BitrotAlgorithm, shardSize: i64, io: ShardIo) -> ShardWriter {
    if algo == HighwayHash256S {
        let file = ShardFileSpec { origvolume, volume, filePath, length, algo, shardSize };
        return ShardWriter::Streaming(newStreamingBitrotWriter(disk, &file, io));
    }
    ShardWriter::Whole(newWholeBitrotWriter(disk, volume, filePath, algo, shardSize))
}

pub fn newBitrotReader(disk: Arc<dyn StorageAPI>, data: Vec<u8>, bucket: &str, filePath: &str, tillOffset: i64, algo: BitrotAlgorithm, sum: Vec<u8>, shardSize: i64) -> Box<dyn ReadAt> {
    if algo == HighwayHash256S {
        let file = ShardReadSpec { volume: bucket, filePath, tillOffset, algo, shardSize };
        return Box::new(newStreamingBitrotReader(disk, data, &file));
    }
    Box::new(newWholeBitrotReader(disk, bucket, filePath, BitrotVerifier { algorithm: algo, sum }, tillOffset))
}

// Close all the readers.
pub async fn closeBitrotReaders(rs: &mut [Option<Box<dyn ReadAt>>]) {
    for r in rs.iter_mut().flatten() {
        r.close().await;
    }
}

// Close all the writers.
pub async fn closeBitrotWriters(ws: &mut [Option<ShardWriter>]) -> Vec<Option<Error>> {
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
pub fn bitrotWriterSum(w: &mut ShardWriter) -> Option<Vec<u8>> {
    w.whole_sum()
}

// bitrotShardFileSize / bitrotVerify moved down into s3lite-types (reloc::erasure): the local drive verifies parts with them.
pub use s3lite_types::reloc::erasure::{bitrotShardFileSize, bitrotVerify, BitrotStreamSpec};

// The chained hash of the self test: each round hashes everything the previous rounds produced.
fn bitrotSelfTestSum(algorithm: BitrotAlgorithm) -> Vec<u8> {
    let mut hash = algorithm.New();
    let mut msg: Vec<u8> = Vec::with_capacity(hash.Size() * hash.BlockSize());
    let mut sum: Vec<u8> = Vec::with_capacity(hash.Size());
    let mut i = 0;
    while i < hash.Size() * hash.BlockSize() {
        let _ = hash.Write(&msg); // Go ignores the returned error
        sum = hash.Sum(&sum[..0]);
        msg.extend_from_slice(&sum);
        hash.Reset();
        i += hash.Size();
    }
    sum
}

// bitrotSelfTest performs a self-test to ensure that bitrot
// algorithms compute correct checksums. If any algorithm
// produces an incorrect checksum it fails with a hard error.
//
// bitrotSelfTest tries to catch any issue in the bitrot implementation
// early instead of silently corrupting data.
pub fn bitrotSelfTest() {
    let mut checksums: HashMap<BitrotAlgorithm, &'static str> = HashMap::new();
    checksums.insert(SHA256, "a7677ff19e0182e4d52e3a3db727804abc82a5818749336369552e54b838b004");
    checksums.insert(BLAKE2b512, "e519b7d84b1c3c917985f544773a35cf265dcab10948be3550320d156bab612124a5ae2ae5a8c73c0eea360f68b0e28136f26e858756dbfe7375a7389f26c669");
    checksums.insert(HighwayHash256, "39c0407ed3f01b18d22c85db4aeff11e060ca5f43131b0126731ca197cd42313");
    checksums.insert(HighwayHash256S, "39c0407ed3f01b18d22c85db4aeff11e060ca5f43131b0126731ca197cd42313");
    for algorithm in bitrotAlgorithms.keys() {
        let algorithm = *algorithm;
        if !algorithm.Available() {
            continue;
        }

        let checksum = match hex::decode(checksums[&algorithm]) {
            Ok(c) => c,
            Err(err) => {
                logger::Fatal(anyhow::Error::new(SelfTestError::Failure), format!("bitrot: failed to decode {} checksum {} for selftest: {}", algorithm, checksums[&algorithm], err), &[]);
                return;
            }
        };
        let sum = bitrotSelfTestSum(algorithm);
        if sum != checksum {
            logger::Fatal(anyhow::Error::new(SelfTestError::Failure), format!("bitrot: {} selftest checksum mismatch: got {} - want {}", algorithm, hex::encode(&sum), hex::encode(&checksum)), &[]);
        }
    }
}
