//! PORT OF go-src/cmd/erasure-coding.go (224 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::vendor::reedsolomon; // github.com/klauspost/reedsolomon (could be backed by reed-solomon-erasure)
use crate::internal::logger;
use crate::internal::bpool;
use xxhash_rust::xxh64::Xxh64;

// Erasure - erasure encoding details.
#[derive(Clone)]
pub struct Erasure {
    pub encoder: Option<Arc<dyn Fn() -> Arc<dyn reedsolomon::Encoder> + Send + Sync>>,
    pub dataBlocks: usize,
    pub parityBlocks: usize,
    pub blockSize: i64,
    // The shared pool of shard buffers (`globalBytePoolCap`) the encode and decode paths take their buffers from. The
    // object layer hands in its own (`with_pool`); a bare `NewErasure` has a small default pool of its own.
    pub pool: Arc<bpool::BytePoolCap>,
}

// The empty coder of a heal that finds nothing to rebuild (Go: the zero `Erasure`).
impl Default for Erasure {
    fn default() -> Self {
        Erasure { encoder: None, dataBlocks: 0, parityBlocks: 0, blockSize: 0, pool: defaultBytePool() }
    }
}

// NewErasure creates a new ErasureStorage.
pub fn NewErasure(ctx: &Ctx, dataBlocks: usize, parityBlocks: usize, blockSize: i64) -> Result<Erasure> {
    // Check the parameters for sanity now.
    if dataBlocks == 0 {
        return Err(anyhow::Error::new(reedsolomon::ShardError::InvShardNum));
    }

    // blockSize reaches here from FileInfo.Erasure, i.e. from xl.meta, which a
    // peer can write, and FileInfo.IsValid() does not check it. A coder with a
    // non-positive block size cannot encode or decode anything, so refusing to
    // build one loses nothing -- but building one leaves every division by
    // e.blockSize downstream (ShardFileSize, ShardFileOffset, and the whole of
    // erasure-decode.go) as an integer divide-by-zero. Reject at the single
    // point where every Erasure value in the process is constructed.
    if blockSize <= 0 {
        return Err(RequestError::InvalidArgument.into());
    }

    if dataBlocks + parityBlocks > 256 {
        return Err(anyhow::Error::new(reedsolomon::ShardError::MaxShardNum));
    }

    let mut e = Erasure {
        encoder: None,
        dataBlocks: dataBlocks,
        parityBlocks: parityBlocks,
        blockSize: blockSize,
        pool: defaultBytePool(),
    };

    // Encoder when needed.
    let enc: Arc<once_cell::sync::OnceCell<Arc<dyn reedsolomon::Encoder>>> = Arc::new(once_cell::sync::OnceCell::new());
    let shardSize = e.ShardSize();
    e.encoder = Some(Arc::new(move || -> Arc<dyn reedsolomon::Encoder> {
        enc.get_or_init(|| {
            match reedsolomon::New(dataBlocks, parityBlocks, &[reedsolomon::WithAutoGoroutines(shardSize as usize)]) {
                Ok(e) => e,
                // Error conditions should be checked above.
                Err(err) => panic!("{}", err),
            }
        })
        .clone()
    }));
    Ok(e)
}

impl Erasure {
    // with_pool makes this coder take its shard buffers from `pool` (the pool of the object layer).
    pub fn with_pool(mut self, pool: Arc<bpool::BytePoolCap>) -> Self {
        self.pool = pool;
        self
    }

    // shard_io is what a streaming shard writer of this coder needs from the engine: the drive timeout and the pool.
    pub fn shard_io(&self, driveTimeout: Duration) -> ShardIo {
        ShardIo { driveTimeout, pool: self.pool.clone() }
    }

    fn encoder(&self) -> Arc<dyn reedsolomon::Encoder> {
        (self.encoder.as_ref().unwrap())()
    }

    // EncodeData encodes the given data and returns the erasure-coded data.
    // It returns an error if the erasure coding failed.
    pub fn EncodeData(&self, ctx: &Ctx, data: &[u8]) -> Result<Vec<Vec<u8>>> {
        if data.len() == 0 {
            return Ok(vec![Vec::new(); self.dataBlocks + self.parityBlocks]);
        }
        let mut encoded = self.encoder().Split(data)?;
        self.encoder().Encode(&mut encoded)?;
        Ok(encoded)
    }

    // DecodeDataBlocks decodes the given erasure-coded data.
    // It only decodes the data blocks but does not verify them.
    // It returns an error if the decoding failed.
    pub fn DecodeDataBlocks(&self, data: &mut [Vec<u8>]) -> Result<()> {
        let mut isZero = 0;
        for b in data.iter() {
            if b.len() == 0 {
                isZero += 1;
            }
        }
        if isZero == 0 || isZero == data.len() {
            // If all are zero, payload is 0 bytes.
            return Ok(());
        }
        self.encoder().ReconstructData(data)
    }

    // DecodeDataAndParityBlocks decodes the given erasure-coded data and verifies it.
    // It returns an error if the decoding failed.
    pub fn DecodeDataAndParityBlocks(&self, ctx: &Ctx, data: &mut [Vec<u8>]) -> Result<()> {
        self.encoder().Reconstruct(data)
    }

    // ShardSize - returns actual shared size from erasure blockSize.
    pub fn ShardSize(&self) -> i64 {
        ceilFrac(self.blockSize, self.dataBlocks as i64)
    }

    // ShardFileSize - returns final erasure size from original size.
    pub fn ShardFileSize(&self, totalLength: i64) -> i64 {
        if totalLength == 0 {
            return 0;
        }
        if totalLength == -1 {
            return -1;
        }
        // NewErasure validates dataBlocks and parityBlocks but not blockSize, and
        // the values reach it from FileInfo.Erasure - i.e. from xl.meta, which a
        // peer can write. Mirrors the guard on ErasureInfo.ShardFileSize; without
        // it a zero block size is an integer divide-by-zero here instead.
        if self.blockSize <= 0 || self.dataBlocks == 0 {
            return 0;
        }
        let numShards = totalLength / self.blockSize;
        let lastBlockSize = totalLength % self.blockSize;
        let lastShardSize = ceilFrac(lastBlockSize, self.dataBlocks as i64);
        numShards * self.ShardSize() + lastShardSize
    }

    // ShardFileOffset - returns the effective offset where erasure reading begins.
    pub fn ShardFileOffset(&self, startOffset: i64, length: i64, totalLength: i64) -> i64 {
        let shardSize = self.ShardSize();
        let shardFileSize = self.ShardFileSize(totalLength);
        let endShard = (startOffset + length) / self.blockSize;
        let tillOffset = std::cmp::min(endShard * shardSize + shardSize, shardFileSize);
        tillOffset
    }
}

// erasureSelfTest performs a self-test to ensure that erasure
// algorithms compute expected erasure codes. If any algorithm
// produces an incorrect value it fails with a hard error.
//
// erasureSelfTest tries to catch any issue in the erasure implementation
// early instead of silently corrupting data.
pub fn erasureSelfTest() {
    // Approx runtime ~1ms
    let mut testConfigs: Vec<[u8; 2]> = Vec::new();
    for total in 4u8..16u8 {
        for data in (total / 2)..total {
            let parity = total - data;
            testConfigs.push([data, parity]);
        }
    }
    let mut got: HashMap<[u8; 2], HashMap<ErasureAlgo, u64>> = HashMap::with_capacity(testConfigs.len());
    // Copied from output of fmt.Printf("%#v", got) at the end.
    let wantList: Vec<([u8; 2], u64)> = vec![
        ([0x2, 0x2], 0x23fb21be2496f5d3), ([0x2, 0x3], 0xa5cd5600ba0d8e7c), ([0x3, 0x1], 0x60ab052148b010b4), ([0x3, 0x2], 0xe64927daef76435a),
        ([0x3, 0x3], 0x672f6f242b227b21), ([0x3, 0x4], 0x571e41ba23a6dc6), ([0x4, 0x1], 0x524eaa814d5d86e2), ([0x4, 0x2], 0x62b9552945504fef),
        ([0x4, 0x3], 0xcbf9065ee053e518), ([0x4, 0x4], 0x9a07581dcd03da8), ([0x4, 0x5], 0xbf2d27b55370113f), ([0x5, 0x1], 0xf71031a01d70daf),
        ([0x5, 0x2], 0x8e5845859939d0f4), ([0x5, 0x3], 0x7ad9161acbb4c325), ([0x5, 0x4], 0xc446b88830b4f800), ([0x5, 0x5], 0xabf1573cc6f76165),
        ([0x5, 0x6], 0x7b5598a85045bfb8), ([0x6, 0x1], 0xe2fc1e677cc7d872), ([0x6, 0x2], 0x7ed133de5ca6a58e), ([0x6, 0x3], 0x39ef92d0a74cc3c0),
        ([0x6, 0x4], 0xcfc90052bc25d20), ([0x6, 0x5], 0x71c96f6baeef9c58), ([0x6, 0x6], 0x4b79056484883e4c), ([0x6, 0x7], 0xb1a0e2427ac2dc1a),
        ([0x7, 0x1], 0x937ba2b7af467a22), ([0x7, 0x2], 0x5fd13a734d27d37a), ([0x7, 0x3], 0x3be2722d9b66912f), ([0x7, 0x4], 0x14c628e59011be3d),
        ([0x7, 0x5], 0xcc3b39ad4c083b9f), ([0x7, 0x6], 0x45af361b7de7a4ff), ([0x7, 0x7], 0x456cc320cec8a6e6), ([0x7, 0x8], 0x1867a9f4db315b5c),
        ([0x8, 0x1], 0xbc5756b9a9ade030), ([0x8, 0x2], 0xdfd7d9d0b3e36503), ([0x8, 0x3], 0x72bb72c2cdbcf99d), ([0x8, 0x4], 0x3ba5e9b41bf07f0),
        ([0x8, 0x5], 0xd7dabc15800f9d41), ([0x8, 0x6], 0xb482a6169fd270f), ([0x8, 0x7], 0x50748e0099d657e8), ([0x9, 0x1], 0xc77ae0144fcaeb6e),
        ([0x9, 0x2], 0x8a86c7dbebf27b68), ([0x9, 0x3], 0xa64e3be6d6fe7e92), ([0x9, 0x4], 0x239b71c41745d207), ([0x9, 0x5], 0x2d0803094c5a86ce),
        ([0x9, 0x6], 0xa3c2539b3af84874), ([0xa, 0x1], 0x7d30d91b89fcec21), ([0xa, 0x2], 0xfa5af9aa9f1857a3), ([0xa, 0x3], 0x84bc4bda8af81f90),
        ([0xa, 0x4], 0x6c1cba8631de994a), ([0xa, 0x5], 0x4383e58a086cc1ac), ([0xb, 0x1], 0x4ed2929a2df690b), ([0xb, 0x2], 0xecd6f1b1399775c0),
        ([0xb, 0x3], 0xc78cfbfc0dc64d01), ([0xb, 0x4], 0xb2643390973702d6), ([0xc, 0x1], 0x3b2a88686122d082), ([0xc, 0x2], 0xfd2f30a48a8e2e9),
        ([0xc, 0x3], 0xd5ce58368ae90b13), ([0xd, 0x1], 0x9c88e2a9d1b8fff8), ([0xd, 0x2], 0xcb8460aa4cf6613), ([0xe, 0x1], 0x78a28bbaec57996e),
    ];
    let mut want: HashMap<[u8; 2], HashMap<ErasureAlgo, u64>> = HashMap::new();
    for (k, v) in wantList {
        let mut m = HashMap::new();
        m.insert(ErasureAlgo(0x1), v);
        want.insert(k, m);
    }
    let mut testData = [0u8; 256];
    for i in 0..testData.len() {
        testData[i] = i as u8;
    }
    let mut ok = true;
    let mut algo: ErasureAlgo = ErasureAlgo(invalidErasureAlgo.0 + 1);
    while algo < lastErasureAlgo {
        for conf in testConfigs.iter() {
            let conf = *conf;
            let failOnErr = |err: Option<Error>| {
                if let Some(err) = err {
                    logger::Fatal(anyhow::Error::new(SelfTestError::Failure), format!("{}: error on self-test [d:{},p:{}]: {}. Unsafe to start server.\n", algo, conf[0], conf[1], err), &[]);
                }
            };
            let e = NewErasure(&Ctx::background(), conf[0] as usize, conf[1] as usize, blockSizeV2);
            let e = match e {
                Ok(e) => e,
                Err(err) => {
                    failOnErr(Some(err));
                    unreachable!()
                }
            };
            let encoded = e.EncodeData(&GlobalContext, &testData[..]);
            let mut encoded = match encoded {
                Ok(v) => v,
                Err(err) => {
                    failOnErr(Some(err));
                    unreachable!()
                }
            };
            let mut hash = Xxh64::new(0);
            for (i, data) in encoded.iter().enumerate() {
                // Write index to keep track of sizes of each.
                hash.update(&[i as u8]);
                hash.update(data);
                let mut m = HashMap::new();
                m.insert(algo, hash.digest());
                got.insert(conf, m);
            }

            let (a, b) = (want.get(&conf), got.get(&conf));
            if a != b {
                eprintln!("{}: error on self-test [d:{},p:{}]: want {:?}, got {:?}", algo, conf[0], conf[1], a, b);
                ok = false;
                continue;
            }
            // Delete first shard and reconstruct...
            let first = encoded[0].clone();
            encoded[0] = Vec::new();
            failOnErr(e.DecodeDataBlocks(&mut encoded).err());
            let (a, b) = (&first, &encoded[0]);
            if a != b {
                eprintln!("{}: error on self-test [d:{},p:{}]: want {:?}, got {:?}", algo, conf[0], conf[1], hex::encode(a), hex::encode(b));
                ok = false;
                continue;
            }
        }
        algo = ErasureAlgo(algo.0 + 1);
    }
    if !ok {
        logger::Fatal(anyhow::Error::new(SelfTestError::Failure), "Erasure Coding self test failed".to_string(), &[]);
    }
}

/// A small pool of block-sized shard buffers for library use and tests; the object layer builds its own sized for the node
/// (`ObjectLayerDeps::byte_pool`) and hands it to the coders it creates (`Erasure::with_pool`).
pub fn defaultBytePool() -> Arc<bpool::BytePoolCap> {
    Arc::new(bpool::NewBytePoolCap(256, blockSizeV2 as isize, blockSizeV2 as isize * 2))
}

// Start-up self test failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum SelfTestError {
    /// errSelfTestFailure: a start-up self test of the coding or bitrot code failed.
    #[error("self test failed. unsafe to start server")]
    Failure,
}
