use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::erasure_server_pool_decom::pool_meta::PoolMeta;
use crate::erasure_server_pool_decom::remembered_pool::RememberedPool;
use crate::erasure_server_pool_decom::constants::POOL_META_VERSION;

// Whether a pool that is both remembered and specified moved to another position.
pub(super) fn pool_order_changed(remembered_pools: &HashMap<&str, RememberedPool>, specified_pools: &HashMap<&str, usize>) -> bool {
    remembered_pools.iter().any(|(cmd_line, remembered)| specified_pools.get(cmd_line).is_some_and(|position| *position != remembered.position))
}

pub(super) fn log_save_failure(ctx: &Ctx, index: usize, error: &Error) {
    if !s3lite_ctx::is_canceled(error) {
        storage_log_if(ctx, Some(&anyhow!("saving pool.bin for pool index {index} failed with: {error}")), &[]);
    }
}

pub fn new_pool_meta(erasure_server_pools: &ErasureServerPools, prev_meta: &PoolMeta) -> PoolMeta {
    let mut new_meta = PoolMeta::default(); // to update write poolMeta fresh.
    // looks like new pool was added we need to update,
    // or this is a fresh installation (or an existing
    // installation with pool removed)
    new_meta.version = POOL_META_VERSION;
    for (index, pool) in erasure_server_pools.server_pools.iter().enumerate() {
        // Preserve any current pool status.
        if let Some(current_pool) = prev_meta.pools.iter().find(|current_pool| current_pool.cmd_line == pool.endpoints.cmd_line) {
            new_meta.pools.push(PoolStatus { id: index as i32, ..current_pool.clone() });
            continue;
        }
        new_meta.pools.push(PoolStatus {
            cmd_line: pool.endpoints.cmd_line.clone(),
            id: index as i32,
            last_update: utc_now(),
            ..Default::default()
        });
    }
    new_meta
}
