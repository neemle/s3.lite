use crate::*;
use s3lite_ctx::Ctx;
use crate::erasure_server_pool_lifecycle::lifecycle_all_pools::LifecycleAllPools;

// migrationHistory is the history of one key in all pools, read once by a
// decommission or rebalance walk for the prechecks of its versions.
#[derive(Default)]
pub struct MigrationHistory {
    pub tier_loaded: bool,
    pub tier_blocked: bool,
    pub loaded: bool,
    pub all: LifecycleAllPools,
}

impl MigrationHistory {
// Load before moving the first version: moving a hot version can overwrite a
    // minority tier revision in the destination, turning it into a free record.
    // That must not change the whole-key expiry decision halfway through a walk.
    pub async fn load_tier(&mut self, ctx: &Ctx, erasure_server_pools: &ErasureServerPools, bucket: &str, object: &str) {
        if self.tier_loaded {
            return;
        }
        let read = erasure_server_pools.read_tier_history(ctx, bucket, &encode_dir_object(object)).await;
        self.tier_blocked = match &read {
            Err(_) => true,
            Ok(tier) => !tier.live_tuples.is_empty(),
        };
        self.tier_loaded = true;
    }
}
