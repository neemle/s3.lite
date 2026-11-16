//! vendor shim `reedsolomon` (owner: G3) -- github.com/klauspost/reedsolomon over the `reed-solomon-erasure`
//! crate (galois_8; same Vandermonde construction / 0x11d polynomial as klauspost's default matrix).
//! Go semantics kept: a zero-length shard means "missing"; `Split` pads all shards to equal size.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use reed_solomon_erasure::galois_8::ReedSolomon as Rs;

/// Option allows to override processing parameters (all ignored by this stand-in).
#[derive(Debug, Clone)]
pub struct Opt(pub &'static str);

pub fn WithMaxGoroutines(n: usize) -> Opt { Opt("maxGoroutines") }
pub fn WithAutoGoroutines(shardSize: usize) -> Opt { Opt("autoGoroutines") }
pub fn WithMinSplitSize(n: usize) -> Opt { Opt("minSplitSize") }
pub fn WithConcurrentStreams(enabled: bool) -> Opt { Opt("concurrentStreams") }
pub fn WithInversionCache(enabled: bool) -> Opt { Opt("inversionCache") }
pub fn WithStreamBlockSize(n: usize) -> Opt { Opt("streamBlockSize") }
pub fn WithFastOneParityMatrix() -> Opt { Opt("fastOneParity") }
pub fn WithCauchyMatrix() -> Opt { Opt("cauchy") }
pub fn WithPAR1Matrix() -> Opt { Opt("par1") }
pub fn WithJerasureMatrix() -> Opt { Opt("jerasure") }
pub fn WithLeopardGF16(enabled: bool) -> Opt { Opt("leopardGF16") }
pub fn WithLeopardGF(enabled: bool) -> Opt { Opt("leopardGF") }
pub fn WithAVX512(enabled: bool) -> Opt { Opt("avx512") }
pub fn WithAVX2(enabled: bool) -> Opt { Opt("avx2") }
pub fn WithSSSE3(enabled: bool) -> Opt { Opt("ssse3") }
pub fn WithGFNI(enabled: bool) -> Opt { Opt("gfni") }
pub fn WithPool(enabled: bool) -> Opt { Opt("pool") }

/// Encoder is an interface to encode Reed-Solomon parity sets for your data.
pub trait Encoder: Send + Sync {
    fn Encode(&self, shards: &mut [Vec<u8>]) -> Result<()>;
    fn Verify(&self, shards: &[Vec<u8>]) -> Result<bool>;
    fn Reconstruct(&self, shards: &mut [Vec<u8>]) -> Result<()>;
    fn ReconstructData(&self, shards: &mut [Vec<u8>]) -> Result<()>;
    fn ReconstructSome(&self, shards: &mut [Vec<u8>], required: &[bool]) -> Result<()>;
    fn Update(&self, shards: &mut [Vec<u8>], newDatashards: &[Vec<u8>]) -> Result<()>;
    fn Split(&self, data: &[u8]) -> Result<Vec<Vec<u8>>>;
    fn Join(&self, dst: &mut dyn std::io::Write, shards: &[Vec<u8>], outSize: usize) -> Result<()>;
}

pub struct reedSolomon {
    dataShards: usize,
    parityShards: usize,
    totalShards: usize,
    rs: Option<Rs>,
}

/// New creates a new encoder and initializes it to the number of data shards and parity shards that you want to use.
pub fn New(dataShards: usize, parityShards: usize, opts: &[Opt]) -> Result<Arc<dyn Encoder>> {
    if dataShards == 0 {
        return Err(anyhow::Error::new(ShardError::InvShardNum));
    }
    if dataShards + parityShards > 256 {
        return Err(anyhow::Error::new(ShardError::MaxShardNum));
    }
    let rs = if parityShards > 0 {
        Some(Rs::new(dataShards, parityShards).map_err(|e| anyhow!("{:?}", e))?)
    } else {
        None
    };
    Ok(Arc::new(reedSolomon { dataShards, parityShards, totalShards: dataShards + parityShards, rs }))
}

/// AllocAligned allocates 'shards' slices, with 'each' bytes.
pub fn AllocAligned(shards: usize, each: usize) -> Vec<Vec<u8>> {
    vec![vec![0u8; each]; shards]
}

fn mapErr(e: reed_solomon_erasure::Error) -> Error {
    use reed_solomon_erasure::Error as E;
    match e {
        E::IncorrectShardSize => anyhow::Error::new(ShardError::ShardSize),
        E::EmptyShard => anyhow::Error::new(ShardError::ShardNoData),
        E::TooFewShards | E::TooFewShardsPresent => anyhow::Error::new(ShardError::TooFewShards),
        other => anyhow!("{:?}", other),
    }
}

impl reedSolomon {
    // checkShards: all non-empty shards must be same size. If nilok, empty shards are allowed.
    fn checkShards(&self, shards: &[Vec<u8>], nilok: bool) -> Result<()> {
        let mut size = 0usize;
        for s in shards {
            if s.len() != 0 {
                if size == 0 {
                    size = s.len();
                } else if size != s.len() {
                    return Err(anyhow::Error::new(ShardError::ShardSize));
                }
            } else if !nilok {
                return Err(anyhow::Error::new(ShardError::ShardNoData));
            }
        }
        if size == 0 {
            return Err(anyhow::Error::new(ShardError::ShardNoData));
        }
        Ok(())
    }

    fn reconstructImpl(&self, shards: &mut [Vec<u8>], dataOnly: bool) -> Result<()> {
        if shards.len() != self.totalShards {
            return Err(anyhow::Error::new(ShardError::TooFewShards));
        }
        self.checkShards(shards, true)?;
        let limit = if dataOnly { self.dataShards } else { self.totalShards };
        let missing = shards[..limit].iter().any(|s| s.len() == 0);
        if !missing {
            return Ok(());
        }
        let present = shards.iter().filter(|s| s.len() != 0).count();
        if present < self.dataShards {
            return Err(anyhow::Error::new(ShardError::TooFewShards));
        }
        let rs = match &self.rs {
            Some(rs) => rs,
            None => return Err(anyhow::Error::new(ShardError::TooFewShards)),
        };
        let mut opt: Vec<Option<Vec<u8>>> = shards.iter_mut().map(|s| if s.len() == 0 { None } else { Some(std::mem::take(s)) }).collect();
        let r = if dataOnly { rs.reconstruct_data(&mut opt) } else { rs.reconstruct(&mut opt) };
        for (i, o) in opt.into_iter().enumerate() {
            if let Some(v) = o {
                shards[i] = v;
            }
        }
        r.map_err(mapErr)
    }
}

impl Encoder for reedSolomon {
    fn Encode(&self, shards: &mut [Vec<u8>]) -> Result<()> {
        if shards.len() != self.totalShards {
            return Err(anyhow::Error::new(ShardError::TooFewShards));
        }
        // Parity shards may be empty: allocate them.
        let size = shards[..self.dataShards].iter().map(|s| s.len()).max().unwrap_or(0);
        if size == 0 {
            return Err(anyhow::Error::new(ShardError::ShardNoData));
        }
        for s in shards[self.dataShards..].iter_mut() {
            if s.len() == 0 {
                *s = vec![0u8; size];
            }
        }
        self.checkShards(shards, false)?;
        match &self.rs {
            Some(rs) => rs.encode(shards).map_err(mapErr),
            None => Ok(()),
        }
    }

    fn Verify(&self, shards: &[Vec<u8>]) -> Result<bool> {
        if shards.len() != self.totalShards {
            return Err(anyhow::Error::new(ShardError::TooFewShards));
        }
        self.checkShards(shards, false)?;
        match &self.rs {
            Some(rs) => rs.verify(shards).map_err(mapErr),
            None => Ok(true),
        }
    }

    fn Reconstruct(&self, shards: &mut [Vec<u8>]) -> Result<()> {
        self.reconstructImpl(shards, false)
    }

    fn ReconstructData(&self, shards: &mut [Vec<u8>]) -> Result<()> {
        self.reconstructImpl(shards, true)
    }

    // TODO(port): only the required shards are reconstructed in Go; here all data shards are.
    fn ReconstructSome(&self, shards: &mut [Vec<u8>], required: &[bool]) -> Result<()> {
        if required.len() == self.totalShards && required[self.dataShards..].iter().any(|b| *b) {
            return self.reconstructImpl(shards, false);
        }
        self.reconstructImpl(shards, true)
    }

    // TODO(port): Update only touches changed shards in Go; here the parity is recomputed.
    fn Update(&self, shards: &mut [Vec<u8>], newDatashards: &[Vec<u8>]) -> Result<()> {
        if newDatashards.len() != self.dataShards {
            return Err(anyhow::Error::new(ShardError::InvalidInput));
        }
        if shards.len() != self.totalShards {
            return Err(anyhow::Error::new(ShardError::InvalidInput));
        }
        for (i, n) in newDatashards.iter().enumerate() {
            if n.len() != 0 {
                shards[i] = n.clone();
            }
        }
        for s in shards[self.dataShards..].iter_mut() {
            s.clear();
        }
        self.Encode(shards)
    }

    fn Split(&self, data: &[u8]) -> Result<Vec<Vec<u8>>> {
        if data.len() == 0 {
            return Err(anyhow::Error::new(ShardError::ShortData));
        }
        let perShard = (data.len() + self.dataShards - 1) / self.dataShards;
        let mut out: Vec<Vec<u8>> = Vec::with_capacity(self.totalShards);
        for i in 0..self.totalShards {
            let mut s = vec![0u8; perShard];
            let start = i * perShard;
            if i < self.dataShards && start < data.len() {
                let end = std::cmp::min(start + perShard, data.len());
                s[..end - start].copy_from_slice(&data[start..end]);
            }
            out.push(s);
        }
        Ok(out)
    }

    fn Join(&self, dst: &mut dyn std::io::Write, shards: &[Vec<u8>], outSize: usize) -> Result<()> {
        if shards.len() < self.dataShards {
            return Err(anyhow::Error::new(ShardError::TooFewShards));
        }
        let shards = &shards[..self.dataShards];
        let mut size = 0usize;
        for s in shards {
            if s.len() == 0 {
                return Err(anyhow::Error::new(ShardError::ReconstructRequired));
            }
            size += s.len();
        }
        if size < outSize {
            return Err(anyhow::Error::new(ShardError::ShortData));
        }
        let mut write = outSize;
        for s in shards {
            if write < s.len() {
                dst.write_all(&s[..write])?;
                break;
            }
            dst.write_all(s)?;
            write -= s.len();
        }
        Ok(())
    }
}

// Failures of the Reed-Solomon coder (klauspost/reedsolomon error values).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum ShardError {
    /// ShardError::InvShardNum will be returned by New, if you attempt to create an Encoder where either data or parity shards is zero or less.
    #[error("cannot create Encoder with less than one data shard or less than zero parity shards")]
    InvShardNum,
    /// ShardError::MaxShardNum will be returned by New, if you attempt to create an Encoder where data and parity shards are bigger than the order of GF(2^8).
    #[error("cannot create Encoder with more than 256 data+parity shards")]
    MaxShardNum,
    /// ShardError::NotSupported is returned when an operation is not supported.
    #[error("operation not supported")]
    NotSupported,
    /// ShardError::ShortData will be returned by Split(), if there isn't enough data to fill the number of shards.
    #[error("not enough data to fill the number of requested shards")]
    ShortData,
    /// ShardError::TooFewShards is returned if too few shards were given to Encode/Verify/Reconstruct/Update.
    #[error("too few shards given")]
    TooFewShards,
    /// ShardError::ShardNoData will be returned if there are no shards, or if the length of all shards is zero.
    #[error("no shard data")]
    ShardNoData,
    /// ShardError::ShardSize is returned if shard length isn't the same for all shards.
    #[error("shard sizes do not match")]
    ShardSize,
    /// ShardError::InvalidInput is returned if invalid input parameter of Update.
    #[error("invalid input")]
    InvalidInput,
    /// ShardError::ReconstructRequired is returned if too few data shards are intact and a reconstruction is required before an operation can complete.
    #[error("reconstruction required as one or more required data shards are nil")]
    ReconstructRequired,
    /// ShardError::ShortBuffer is returned when a buffer is too small.
    #[error("short buffer")]
    ShortBuffer,
}
