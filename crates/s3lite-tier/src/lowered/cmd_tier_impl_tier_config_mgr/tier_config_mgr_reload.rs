use std::sync::Arc;
use crate::cmd::{
    TierConfigMgr, TierConfigReloading, load_tier_config,
};
use anyhow::Result;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_etcd::cmd::ConfigError;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_time::Timestamp;
use s3lite_ctx::Ctx;

#[async_trait::async_trait]
impl TierConfigReloading for TierConfigMgr {
    // Reload updates config by reloading remote tier config from config store.
    async fn reload(&self, ctx: &Ctx, obj_api: &dyn ObjectLayer) -> Result<()> {
        let new_config = load_tier_config(self.repl, self.host, ctx, obj_api).await;

        let _g = self.rw_mutex.write();

        let new_config = match new_config {
            Ok(config) => config,
            Err(error) => {
                if s3lite_errkit::has(&error, &ConfigError::NotFound) {
                    // nothing to reload
                    // To maintain the invariance that lastRefreshedAt records the
                    // timestamp of last successful refresh
                    *self.last_refreshed_at.write() = utc_now();
                    return Ok(());
                }
                return Err(error);
            }
        };

        // Reset drivercache built using current config
        self.drivercache.write().clear();
        // Remove existing tier configs
        self.tiers.write().clear();
        // Copy over the new tier configs
        for (k, tier) in new_config.tiers.read().iter() {
            self.tiers.write().insert(k.clone(), tier.clone());
        }
        *self.last_refreshed_at.write() = utc_now();
        Ok(())
    }

    fn refreshed_at(&self) -> Timestamp {
        let _g = self.rw_mutex.read();
        *self.last_refreshed_at.read()
    }

    // Init initializes tier configuration reading from objAPI
    async fn initialize(self: Arc<Self>, ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>) -> Result<()> {
        let error = self.reload(ctx, &*obj_api).await;
        if self.host.node.is_dist_erasure() {
            self.spawn_refresh(ctx, obj_api);
        }
        error
    }

}
