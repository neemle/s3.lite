//! The host of the listing cache (`s3lite_metacache::MetacacheHost`): the debug switch, the object layer, the bucket
//! configuration systems and the lifecycle / replication trigger of the process, read from the state the host was
//! built over on every call, because statics and services do not move into a library crate. One value serves every
//! manager and every listing; nothing is installed process-wide. The node's manager is built over
//! [`metacacheOf`] (`infra.metacache`, installed while the process state is wired); tests build their own
//! manager over their own host.
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_metacache::{BucketListingMeta, DeleteAllSupport, MetacacheHost};

/// The host of the listing cache of the running server: reads the live state it was built over on every call.
pub struct RootMetacacheHost {
    app: &'static AppState,
}

impl RootMetacacheHost {
    /// The host over a process state.
    pub fn of(app: &'static AppState) -> Self {
        Self { app }
    }
}

#[async_trait::async_trait]
impl MetacacheHost for RootMetacacheHost {
    fn sys_dirs(&self) -> SysDirs {
        self.app.rt.sys_dirs()
    }

    fn decrypter(&self) -> &dyn s3lite_types::cmd::MetaDecrypter {
        &self.app.cfg
    }

    fn debug_log(&self) -> bool {
        *serverDebugLog
    }

    fn object_layer_ready(&self) -> bool {
        self.app.infra.objects.clone().is_some()
    }

    fn delete_all_support(&self) -> DeleteAllSupport {
        match self.app.infra.objects.clone() {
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
        if let Some(objAPI) = self.app.infra.objects.clone()
            && let Some(ez) = objAPI.as_any().downcast_ref::<erasureServerPools>() {
                ez.deleteAll(ctx, bucket, prefix).await;
            }
    }

    async fn bucket_listing_meta(&self, ctx: &Ctx, bucket: &str) -> BucketListingMeta {
        let lc = self.app.ilm.lifecycle_sys.Get(bucket).await.ok().map(Arc::new);
        let vc = self.app.buckets.bucket_versioning_sys.Get(bucket).await.ok();

        // Check if bucket is object locked.
        let rcfg = self.app.buckets.bucket_object_lock_sys.Get(bucket).await.ok();
        let replCfg = self.app.buckets.bucket_metadata_sys.GetReplicationConfig(ctx, bucket).await.ok().map(|r| (*r.0).clone());
        let tgts = self.app.repl.bucket_target_sys.ListBucketTargets(ctx, bucket).ok();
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
        self.app.buckets.bucket_versioning_sys.Get(bucket).await.ok()
    }

    fn trigger_expiry_and_repl(&self, ctx: &Ctx, o: &listPathOptions, entry: &mut metaCacheEntry) -> bool {
        triggerExpiryAndRepl(self.app, ctx, o, entry)
    }
}

/// The listing cache manager of `app`, built over the host that reads that state on first use (the composition root
/// installs it while wiring; the object layer dependencies find it there).
pub fn metacacheOf(app: &'static AppState) -> Arc<metacacheManager> {
    let mut slot = app.infra.metacache.write();
    slot.get_or_insert_with(|| metacacheManager::new(Arc::new(RootMetacacheHost::of(app)))).clone()
}
