//! Installs the environment of `s3lite-metacache` (`s3lite_metacache::env`): the listing cache reads the debug switch, the
//! object layer, the bucket configuration systems and the lifecycle / replication trigger of the process through the
//! `MetacacheEnv` hook, because statics and services do not move into a library crate. Called once from `init_all`; the
//! implementation is stateless and reads the live statics.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::cmd::*;
use super::lower::*;
use std::sync::Arc;
use s3lite_ctx::Ctx;
use s3lite_metacache::{set_env, BucketListingMeta, DeleteAllSupport, MetacacheEnv};

struct RootMetacacheEnv;

#[async_trait::async_trait]
impl MetacacheEnv for RootMetacacheEnv {
    fn debug_log(&self) -> bool {
        *serverDebugLog
    }

    fn object_layer_ready(&self) -> bool {
        newObjectLayerFn().is_some()
    }

    fn delete_all_support(&self) -> DeleteAllSupport {
        match newObjectLayerFn() {
            None => DeleteAllSupport::NoObjectLayer,
            Some(objAPI) => {
                if objAPI.as_any().downcast_ref::<erasureServerPools>().is_some() {
                    DeleteAllSupport::Supported
                } else {
                    DeleteAllSupport::Unsupported
                }
            }
        }
    }

    async fn delete_all(&self, ctx: &Ctx, bucket: &str, prefix: &str) {
        if let Some(objAPI) = newObjectLayerFn() {
            if let Some(ez) = objAPI.as_any().downcast_ref::<erasureServerPools>() {
                ez.deleteAll(ctx, bucket, prefix).await;
            }
        }
    }

    async fn bucket_listing_meta(&self, ctx: &Ctx, bucket: &str) -> BucketListingMeta {
        let lc = app().ilm.lifecycle_sys.Get(bucket).await.ok().map(Arc::new);
        let vc = app().buckets.bucket_versioning_sys.Get(bucket).await.ok();

        // Check if bucket is object locked.
        let rcfg = app().buckets.bucket_object_lock_sys.Get(bucket).await.ok();
        let replCfg = app().buckets.bucket_metadata_sys.GetReplicationConfig(ctx, bucket).await.ok().map(|r| (*r.0).clone());
        let tgts = app().repl.bucket_target_sys.ListBucketTargets(ctx, bucket).ok();
        BucketListingMeta {
            lifecycle: lc,
            versioning: vc,
            retention: rcfg.unwrap_or_default(),
            replication: replicationConfig {
                Config: replCfg,
                remotes: tgts,
                ..Default::default()
            },
        }
    }

    async fn bucket_versioning(&self, bucket: &str) -> Option<crate::internal::bucket::versioning::Versioning> {
        app().buckets.bucket_versioning_sys.Get(bucket).await.ok()
    }

    fn trigger_expiry_and_repl(&self, ctx: &Ctx, o: &listPathOptions, entry: &mut metaCacheEntry) -> bool {
        triggerExpiryAndRepl(ctx, o, entry)
    }
}

static ROOT_METACACHE_ENV: RootMetacacheEnv = RootMetacacheEnv;

/// Hands the root's process-wide state to `s3lite-metacache`; false when an environment was installed before.
pub fn install_metacache_env() -> bool {
    set_env(&ROOT_METACACHE_ENV)
}
