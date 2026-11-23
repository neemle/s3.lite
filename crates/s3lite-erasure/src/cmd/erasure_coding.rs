//! PORT OF go-src/cmd/erasure-coding.go (224 lines)
#![warn(unused_must_use)]
use anyhow::{anyhow, bail};
use crate::cmd::bitrot::ShardIo;
use crate::cmd::shard_coder::{ShardCoder, ShardError};
use s3lite_config::internal::config;
use s3lite_hash::internal::hash;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_kernel::domain::kernel::miscutil::ceil_frac;
use s3lite_types::domain::types::typed_errors::RequestError;
use s3lite_types::prelude::{Error, Result};
use s3lite_types::reloc::misc::BLOCK_SIZE_V2;
use std::sync::Arc;
use std::time::Duration;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_ctx::Ctx;
use crate::internal::bpool;
use xxhash_rust::xxh64::Xxh64;

// Erasure - erasure encoding details.
#[derive(Clone)]
pub struct Erasure {
    // The shard coder, built on first use (a coder costs a matrix inversion table; most calls never need one).
    coder: Arc<std::sync::OnceLock<ShardCoder>>,
    pub data_blocks: usize,
    pub parity_blocks: usize,
    pub block_size: i64,
    // The shared pool of shard buffers (`globalBytePoolCap`) the encode and decode paths take their buffers from. The
    // object layer hands in its own (`with_pool`); a bare `NewErasure` has a small default pool of its own.
    pub pool: Arc<bpool::BytePoolCap>,
}

// The empty coder of a heal that finds nothing to rebuild (Go: the zero `Erasure`).
impl Default for Erasure {
    fn default() -> Self {
        Erasure { coder: Default::default(), data_blocks: 0, parity_blocks: 0, block_size: 0, pool: default_byte_pool() }
    }
}

// NewErasure creates a new ErasureStorage.
pub fn new_erasure(_ctx: &Ctx, data_blocks: usize, parity_blocks: usize, block_size: i64) -> Result<Erasure> {
    // Check the parameters for sanity now.
    if data_blocks == 0 {
        return Err(anyhow::Error::new(ShardError::InvShardNum));
    }

    // blockSize reaches here from FileInfo.Erasure, i.e. from xl.meta, which a
    // peer can write, and FileInfo.IsValid() does not check it. A coder with a
    // non-positive block size cannot encode or decode anything, so refusing to
    // build one loses nothing -- but building one leaves every division by
    // e.blockSize downstream (ShardFileSize, ShardFileOffset, and the whole of
    // erasure-decode.go) as an integer divide-by-zero. Reject at the single
    // point where every Erasure value in the process is constructed.
    if block_size <= 0 {
        return Err(RequestError::InvalidArgument.into());
    }

    if data_blocks + parity_blocks > 256 {
        return Err(anyhow::Error::new(ShardError::MaxShardNum));
    }

    Ok(Erasure { coder: Default::default(), data_blocks, parity_blocks, block_size, pool: default_byte_pool() })
}

impl Erasure {
    // with_pool makes this coder take its shard buffers from `pool` (the pool of the object layer).
    pub fn with_pool(mut self, pool: Arc<bpool::BytePoolCap>) -> Self {
        self.pool = pool;
        self
    }

    // shard_io is what a streaming shard writer of this coder needs from the engine: the drive timeout and the pool.
    pub fn shard_io(&self, drive_timeout: Duration) -> ShardIo {
        ShardIo { drive_timeout, pool: self.pool.clone() }
    }

    // The shard coder of this geometry, built on first use. A geometry made by `new_erasure` always has one; the empty
    // coder of a heal that finds nothing to rebuild (`Default`) has none.
    fn encoder(&self) -> Result<&ShardCoder> {
        if let Some(coder) = self.coder.get() {
            return Ok(coder);
        }
        let coder = ShardCoder::new(self.data_blocks, self.parity_blocks)?;
        Ok(self.coder.get_or_init(|| coder))
    }

    // EncodeData encodes the given data and returns the erasure-coded data.
    // It returns an error if the erasure coding failed.
    pub fn encode_data(&self, _ctx: &Ctx, data: &[u8]) -> Result<Vec<Vec<u8>>> {
        if data.is_empty() {
            return Ok(vec![Vec::new(); self.data_blocks + self.parity_blocks]);
        }
        let coder = self.encoder()?;
        coder.split(data).and_then(|mut shards| coder.encode(&mut shards).map(|()| shards)).map_err(Error::from)
    }

    // DecodeDataBlocks decodes the given erasure-coded data.
    // It only decodes the data blocks but does not verify them.
    // It returns an error if the decoding failed.
    pub fn decode_data_blocks(&self, data: &mut [Vec<u8>]) -> Result<()> {
        let missing = data.iter().filter(|shard| shard.is_empty()).count();
        if missing == 0 || missing == data.len() {
            // Nothing is missing, or all are zero: the payload is 0 bytes.
            return Ok(());
        }
        Ok(self.encoder()?.reconstruct_data(data)?)
    }

    // DecodeDataAndParityBlocks decodes the given erasure-coded data and verifies it.
    // It returns an error if the decoding failed.
    pub fn decode_data_and_parity_blocks(&self, _ctx: &Ctx, data: &mut [Vec<u8>]) -> Result<()> {
        Ok(self.encoder()?.reconstruct(data)?)
    }

    // ShardSize - returns actual shared size from erasure blockSize.
    pub fn shard_size(&self) -> i64 {
        ceil_frac(self.block_size, self.data_blocks as i64)
    }

    // ShardFileSize - returns final erasure size from original size.
    pub fn shard_file_size(&self, total_length: i64) -> i64 {
        if total_length == 0 {
            return 0;
        }
        if total_length == -1 {
            return -1;
        }
        // NewErasure validates dataBlocks and parityBlocks but not blockSize, and
        // the values reach it from FileInfo.Erasure - i.e. from xl.meta, which a
        // peer can write. Mirrors the guard on ErasureInfo.ShardFileSize; without
        // it a zero block size is an integer divide-by-zero here instead.
        if self.block_size <= 0 {
            return 0;
        }
        let num_shards = total_length / self.block_size;
        let last_block_size = total_length % self.block_size;
        let last_shard_size = ceil_frac(last_block_size, self.data_blocks as i64);
        num_shards * self.shard_size() + last_shard_size
    }

    // ShardFileOffset - returns the effective offset where erasure reading begins.
    pub fn shard_file_offset(&self, start_offset: i64, length: i64, total_length: i64) -> i64 {
        let shard_size = self.shard_size();
        let shard_file_size = self.shard_file_size(total_length);
        let end_shard = (start_offset + length) / self.block_size;
        
        std::cmp::min(end_shard * shard_size + shard_size, shard_file_size)
    }
}

// erasureSelfTest performs a self-test to ensure that erasure
// algorithms compute expected erasure codes. A wrong value is an error:
// the caller refuses to start instead of silently corrupting data later.
pub fn erasure_self_test() -> Result<()> {
    check_erasure_digests(SELF_TEST_WANT)
}

// Every [data, parity] configuration of the table must produce shards with the expected digest.
fn check_erasure_digests(want: &[([u8; 2], u64)]) -> Result<()> {
    let test_data: [u8; 256] = std::array::from_fn(|i| i as u8);
    for (config, digest) in want {
        check_erasure_config(*config, *digest, &test_data)?;
    }
    Ok(())
}

// Encodes the test data, loses the first shard, reconstructs it and checks the digest of all the shards.
fn check_erasure_config(config: [u8; 2], want: u64, test_data: &[u8]) -> Result<()> {
    let [data, parity] = config;
    let erasure = new_erasure(&Ctx::background(), data as usize, parity as usize, BLOCK_SIZE_V2)?;
    let shards = erasure.encode_data(&GLOBAL_CONTEXT, test_data).and_then(|mut shards| {
        shards[0] = Vec::new();
        erasure.decode_data_blocks(&mut shards).map(|()| shards)
    })?;
    let mut hash = Xxh64::new(0);
    for (index, shard) in shards.iter().enumerate() {
        // Write index to keep track of sizes of each.
        hash.update(&[index as u8]);
        hash.update(shard);
    }
    let got = hash.digest();
    if got != want {
        bail!("error on self-test [d:{data},p:{parity}]: want {want:#x}, got {got:#x}. Unsafe to start server.");
    }
    Ok(())
}

// Copied from output of fmt.Printf("%#v", got) at the end.
const SELF_TEST_WANT: &[([u8; 2], u64)] = &[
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

/// A small pool of block-sized shard buffers for library use and tests; the object layer builds its own sized for the node
/// (`ObjectLayerDeps::byte_pool`) and hands it to the coders it creates (`Erasure::with_pool`).
pub fn default_byte_pool() -> Arc<bpool::BytePoolCap> {
    Arc::new(bpool::new_byte_pool_cap(256, BLOCK_SIZE_V2 as isize, BLOCK_SIZE_V2 as isize * 2))
}

// Start-up self test failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum SelfTestError {
    /// errSelfTestFailure: a start-up self test of the coding or bitrot code failed.
    #[error("self test failed. unsafe to start server")]
    Failure,
}

#[cfg(test)]
mod tests;
