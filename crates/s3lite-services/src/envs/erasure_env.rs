//! Installs the environment of `s3lite-erasure` (`s3lite_erasure::env`): the engine reads the process-wide state of the
//! root (drive config, ...) and the storage adapters through the `EngineEnv` hook, because statics and the sibling
//! adapter crates do not link into the engine. Called once from `init_all`; the implementation is stateless and
//! reads the live statics.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::cmd::*;
use super::lower::*;
use s3lite_ctx::Ctx;
use s3lite_erasure::env::{set_env, storageOpts, EngineEnv};
use std::sync::Arc;
use std::time::Duration;

struct RootEngineEnv;

#[async_trait::async_trait]
impl EngineEnv for RootEngineEnv {
    fn drive_max_timeout(&self) -> Duration {
        app().cfg.drive_config.read().GetMaxTimeout()
    }

    fn rename_all(&self, src: &str, dst: &str, base_dir: &str) -> anyhow::Result<()> {
        renameAll(src, dst, base_dir)
    }

    async fn save_healing_tracker(&self, ctx: &Ctx, tracker: &mut healingTracker) -> anyhow::Result<()> {
        tracker.save(ctx).await
    }

    fn new_storage_api(&self, endpoint: Endpoint, opts: storageOpts) -> anyhow::Result<Arc<dyn StorageAPI>> {
        newStorageAPIImpl(endpoint, opts)
    }
}

static ROOT_ENGINE_ENV: RootEngineEnv = RootEngineEnv;

/// Installs the engine environment (first install wins).
pub fn install_erasure_env() {
    set_env(&ROOT_ENGINE_ENV);
}
