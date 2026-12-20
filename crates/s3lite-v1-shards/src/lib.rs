//! Erasure sharding and integrity hashes of stored data in the current on-disk format (specification node 1B): which
//! set holds an object, which shard each drive of a set holds, how a block is cut into data and parity shards, and how
//! a shard file frames each block with its hash.

mod bitrot;
mod coder;
mod digest;
mod format;
mod geometry;
mod matrix;
mod placement;
mod read;
mod scan;

pub use digest::whole_file_sum;
pub use format::V1Shards;

#[cfg(test)]
mod tests;
