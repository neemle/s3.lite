//! The pools of an object layer and the erasure sets of each pool, as the admin handlers read them (DOS-106): the handlers ask the
//! object layer through this trait instead of naming the concrete pools type; only this crate knows the downcast.
#![warn(unused_must_use)]
use crate::erasure_server_pool::ErasureServerPools;
use s3lite_batch::batch_policy_port::BatchPolicySnapshotHandle;
use s3lite_ilm::ExpiryOp;
use s3lite_objects::erasure::ErasureObjects;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_s3client::pkg::set;
use s3lite_sets::erasure_sets::ErasureSets;
use base64::Engine as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_metacache::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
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
