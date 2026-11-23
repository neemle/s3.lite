//! Tier ownership and pool maintenance: the narrow ports forward to the inherent methods of `ErasureServerPools`.
#![warn(unused_must_use)]
use super::super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;

#[async_trait::async_trait]
impl TierRemoteOwnership for ErasureServerPools {
    async fn delete_tier_tuple(&self, ctx: &Ctx, bucket: &str, object: &str, tuple: TierRemoteTuple) -> Result<()> {
        ErasureServerPools::delete_tier_tuple(self, ctx, bucket, object, tuple).await
    }
}

#[async_trait::async_trait]
impl PoolsMaintenance for ErasureServerPools {
    async fn delete_all(&self, ctx: &Ctx, bucket: &str, prefix: &str) {
        ErasureServerPools::delete_all(self, ctx, bucket, prefix).await
    }
    async fn sweep_purged_markers(&self, ctx: &Ctx) {
        sweep_purged_markers(ctx, self).await
    }
    async fn delete_bucket_on_peers(&self, path: &str) {
        let _ = self.s3_peer.delete_bucket(&GLOBAL_CONTEXT, path, DeleteBucketOptions::default()).await;
    }
    async fn load_prefix_usage(&self, ctx: &tokio_util::sync::CancellationToken, bucket: &str) -> Result<std::collections::HashMap<String, u64>> {
        load_prefix_usage_of_pools(self, ctx, bucket).await
    }
}
