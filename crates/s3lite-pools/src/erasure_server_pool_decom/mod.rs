//! PORT OF go-src/cmd/erasure-server-pool-decom.go (1682 lines)

#![warn(unused_must_use)]

#[cfg(test)]
mod pool_meta_tests;
#[cfg(test)]
mod pool_order_tests;

mod pool_meta;
mod remembered_pool;
mod pool_order;
mod constants;
mod pool_meta_corrupt;
mod erasure_server_pools;

pub use pool_meta::PoolMeta;
pub use pool_order::new_pool_meta;
pub use constants::{POOL_META_FORMAT, POOL_META_NAME, POOL_META_VERSION, POOL_META_VERSION_V1};
pub use pool_meta_corrupt::PoolMetaCorrupt;

