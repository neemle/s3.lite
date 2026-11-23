use crate::erasure_server_pool::ErasureServerPools;
use crate::erasure_server_pool_rebalance::REBAL_STARTED;
use s3lite_service_core::cmd::hub_ports::PoolDecommissionControl;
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
