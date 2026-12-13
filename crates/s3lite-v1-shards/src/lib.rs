//! Erasure sharding and integrity hashes of stored data in the current on-disk format (specification node 1B).

mod bitrot;
mod format;

pub use format::V1Shards;

#[cfg(test)]
mod tests;
