use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_time::Timestamp;
use crate::prelude::*;
use s3lite_rt::supervisor::spawn_supervised;
use s3lite_ctx::Ctx;
use crate::admin_types;
use crate::internal::logger;
use super::*;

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
