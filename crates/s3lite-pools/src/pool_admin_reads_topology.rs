//! The pools of an object layer and the erasure sets of each pool, as the admin handlers read them (DOS-106): the handlers ask the
//! object layer through this trait instead of naming the concrete pools type; only this crate knows the downcast.
#![warn(unused_must_use)]
use super::*;
use s3lite_ports::ports::locking::NetLocker;
use std::sync::Arc;

/// The topology of an object layer that is made of server pools.
pub trait PoolTopology {
    /// How many pools the server has.
    fn pool_count(&self) -> usize;
    /// The erasure sets of one pool.
    fn pool_sets(&self, pool: usize) -> Option<Arc<ErasureSets>>;
    /// One erasure set of a pool.
    fn erasure_set(&self, pool: usize, set: usize) -> Option<Arc<ErasureObjects>>;
    /// The lockers of the erasure sets of one pool (what a forced unlock asks to release a lock).
    fn pool_lockers(&self, pool: usize) -> Vec<Arc<dyn NetLocker>>;
}

fn pools_of(layer: &dyn ObjectLayer) -> &ErasureServerPools {
    layer.as_any().downcast_ref::<ErasureServerPools>().expect("the object layer of the server is the erasure server pools")
}

impl PoolTopology for dyn ObjectLayer + '_ {
    fn pool_count(&self) -> usize {
        pools_of(self).server_pools.len()
    }
    fn pool_sets(&self, pool: usize) -> Option<Arc<ErasureSets>> {
        pools_of(self).server_pools.get(pool).cloned()
    }
    fn erasure_set(&self, pool: usize, set: usize) -> Option<Arc<ErasureObjects>> {
        pools_of(self).server_pools.get(pool)?.sets.get(set).cloned()
    }
    fn pool_lockers(&self, pool: usize) -> Vec<Arc<dyn NetLocker>> {
        pools_of(self).server_pools.get(pool).map(|sets| sets.erasure_lockers.iter().flat_map(|lockers| lockers.iter().cloned()).collect()).unwrap_or_default()
    }
}

#[cfg(test)]
mod pool_admin_reads_topology_tests;
