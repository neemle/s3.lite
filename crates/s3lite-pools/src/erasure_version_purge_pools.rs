use crate::erasure_server_pool::ErasureServerPools;
use base64::Engine as _;
use s3lite_service_core::prelude::Result;
use s3lite_ctx::Ctx;

impl ErasureServerPools {
    pub async fn check_purge_absent(&self, ctx: &Ctx, bucket: &str, object: &str, version_id: &str) -> Result<()> {
        let z = self;
        for pool in &z.server_pools {
            pool.get_hashed_set(object).check_purge_absent(ctx, bucket, object, version_id).await?;
        }
        Ok(())
    }
}
