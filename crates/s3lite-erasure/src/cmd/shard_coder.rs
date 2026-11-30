//! The Reed-Solomon shard coder of the object engine: the `reed-solomon-erasure` crate (GF(2^8), 0x11d polynomial,
//! Vandermonde matrix: the codewords klauspost/reedsolomon writes, pinned by the golden and the pkgdiff tests) with the
//! two conventions of the engine on top: a zero-length shard is a missing shard, and `split` pads every shard to the
//! same size.
use reed_solomon_erasure::galois_8::ReedSolomon;

#[cfg(test)]
mod tests;

/// Failures of the shard coder.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ShardError {
    #[error("cannot create Encoder with less than one data shard or less than zero parity shards")]
    InvShardNum,
    #[error("cannot create Encoder with more than 256 data+parity shards")]
    MaxShardNum,
    #[error("not enough data to fill the number of requested shards")]
    ShortData,
    #[error("too few shards given")]
    TooFewShards,
    #[error("no shard data")]
    ShardNoData,
    #[error("shard sizes do not match")]
    ShardSize,
    #[error("reed-solomon: {0}")]
    Codec(reed_solomon_erasure::Error),
}

impl From<reed_solomon_erasure::Error> for ShardError {
    fn from(error: reed_solomon_erasure::Error) -> Self {
        use reed_solomon_erasure::Error as E;
        match error {
            E::IncorrectShardSize => ShardError::ShardSize,
            E::EmptyShard => ShardError::ShardNoData,
            E::TooFewShards | E::TooFewShardsPresent => ShardError::TooFewShards,
            other => ShardError::Codec(other),
        }
    }
}

/// Encoder of `data` data shards and `parity` parity shards.
pub struct ShardCoder {
    data: usize,
    total: usize,
    // None for a set without parity: nothing to compute.
    rs: Option<ReedSolomon>,
}

impl ShardCoder {
    pub fn new(data: usize, parity: usize) -> Result<Self, ShardError> {
        if data == 0 {
            return Err(ShardError::InvShardNum);
        }
        let total = data.saturating_add(parity);
        if total > 256 {
            return Err(ShardError::MaxShardNum);
        }
        if parity == 0 {
            return Ok(ShardCoder { data, total, rs: None });
        }
        ReedSolomon::new(data, parity).map(|rs| ShardCoder { data, total, rs: Some(rs) }).map_err(ShardError::from)
    }

    /// Cuts `data` into the data shards (the last one zero padded) and appends zeroed parity shards.
    pub fn split(&self, data: &[u8]) -> Result<Vec<Vec<u8>>, ShardError> {
        if data.is_empty() {
            return Err(ShardError::ShortData);
        }
        let per_shard = data.len().div_ceil(self.data);
        let mut out: Vec<Vec<u8>> = data.chunks(per_shard).map(<[u8]>::to_vec).collect();
        out.resize_with(self.total, Vec::new);
        for shard in out.iter_mut() {
            shard.resize(per_shard, 0);
        }
        Ok(out)
    }

    /// Computes the parity shards of a full shard set.
    pub fn encode(&self, shards: &mut [Vec<u8>]) -> Result<(), ShardError> {
        if shards.len() != self.total {
            return Err(ShardError::TooFewShards);
        }
        check_shards(shards, false)?;
        match &self.rs {
            Some(rs) => rs.encode(shards).map_err(ShardError::from),
            None => Ok(()),
        }
    }

    /// Rebuilds the missing (empty) data shards.
    pub(crate) fn reconstruct_data(&self, shards: &mut [Vec<u8>]) -> Result<(), ShardError> {
        self.reconstruct_impl(shards, true)
    }

    /// Rebuilds all missing (empty) shards.
    pub fn reconstruct(&self, shards: &mut [Vec<u8>]) -> Result<(), ShardError> {
        self.reconstruct_impl(shards, false)
    }

    fn reconstruct_impl(&self, shards: &mut [Vec<u8>], data_only: bool) -> Result<(), ShardError> {
        if shards.len() != self.total {
            return Err(ShardError::TooFewShards);
        }
        check_shards(shards, true)?;
        let limit = if data_only { self.data } else { self.total };
        if shards[..limit].iter().all(|shard| !shard.is_empty()) {
            return Ok(());
        }
        let Some(rs) = &self.rs else { return Err(ShardError::TooFewShards) };
        if shards.iter().filter(|shard| !shard.is_empty()).count() < self.data {
            return Err(ShardError::TooFewShards);
        }
        let mut opt: Vec<Option<Vec<u8>>> = shards.iter_mut().map(|shard| Some(std::mem::take(shard)).filter(|taken| !taken.is_empty())).collect();
        let result = if data_only { rs.reconstruct_data(&mut opt) } else { rs.reconstruct(&mut opt) };
        for (slot, shard) in shards.iter_mut().zip(opt) {
            *slot = shard.unwrap_or_default();
        }
        result.map_err(ShardError::from)
    }
}

// All non-empty shards must have the same size; empty ones are only allowed when `empty_ok`.
fn check_shards(shards: &[Vec<u8>], empty_ok: bool) -> Result<(), ShardError> {
    let mut size = 0usize;
    for shard in shards {
        if shard.is_empty() {
            if !empty_ok {
                return Err(ShardError::ShardNoData);
            }
        } else if size == 0 {
            size = shard.len();
        } else if size != shard.len() {
            return Err(ShardError::ShardSize);
        }
    }
    if size == 0 {
        return Err(ShardError::ShardNoData);
    }
    Ok(())
}
