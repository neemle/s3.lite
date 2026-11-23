use crate::erasure_server_pool::ErasureServerPools;
use crate::erasure_server_pool_rebalance::REBAL_STARTED;
use s3lite_service_core::cmd::hub_ports::PoolDecommissionControl;
use s3lite_erasure::prelude::Engine as _;
use s3lite_etcd::cmd::Engine as _;
use s3lite_metacache::prelude::Engine as _;
use s3lite_ports::prelude::Engine as _;
use s3lite_service_core::prelude::Engine as _;
use s3lite_types::prelude::Engine as _;
use s3lite_xl_storage::prelude::Engine as _;

impl ErasureServerPools {
    pub fn is_suspended(&self, index: usize) -> bool {
        // z.poolMetaMutex.RLock() -- poolMeta is guarded by its own lock here
        self.pool_meta.read().is_suspended(index)
    }

    pub fn is_pool_rebalancing(&self, pool_index: usize) -> bool {
        let guard = self.rebal_meta.read();

        let Some(meta) = guard.as_ref() else { return false };
        if !meta.stopped_at.is_zero() {
            return false;
        }
        let stats = meta.pool_stats[pool_index].as_ref().unwrap();
        stats.participating && stats.info.status == REBAL_STARTED
    }
}
