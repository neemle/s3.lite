//! Parity over GF(2^8): the systematic Vandermonde matrix of the specification.

use crate::geometry::Geometry;
use reed_solomon_erasure::Error;
use reed_solomon_erasure::galois_8::ReedSolomon;
use s3lite_stored_model::ShardError;

pub fn refused(error: Error) -> ShardError {
    match error {
        Error::TooFewShardsPresent => ShardError::Invalid("too few shards for the matrix"),
        _ => ShardError::Invalid("shards the matrix cannot take"),
    }
}

pub struct Matrix {
    data_shards: usize,
    parity_shards: usize,
    /// Absent without parity.
    code: Option<ReedSolomon>,
}

impl Matrix {
    pub fn new(geometry: &Geometry) -> Self {
        let data_shards = geometry.data_shards();
        let parity_shards = geometry.parity_shards();
        Self {
            data_shards,
            parity_shards,
            code: ReedSolomon::new(data_shards, parity_shards).ok(),
        }
    }

    /// The parity shards of `data`, which holds every data shard at one length, not zero.
    pub fn parity(&self, data: &[Vec<u8>]) -> Result<Vec<Vec<u8>>, ShardError> {
        let length = data.first().map_or(0, Vec::len);
        let mut parity = vec![vec![0; length]; self.parity_shards];
        let coded = self
            .code
            .as_ref()
            .map_or(Ok(()), |code| code.encode_sep(data, &mut parity));
        coded.map(|()| parity).map_err(refused)
    }

    /// The data shards in order, joined, from all the shards of which at least as many as data shards are present.
    pub fn join(&self, mut shards: Vec<Option<Vec<u8>>>) -> Result<Vec<u8>, ShardError> {
        let rebuilt = self
            .code
            .as_ref()
            .map_or(Ok(()), |code| code.reconstruct_data(&mut shards));
        let joined = || shards.into_iter().take(self.data_shards).flatten().flatten().collect();
        rebuilt.map(|()| joined()).map_err(refused)
    }
}
