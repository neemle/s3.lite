use crate::erasure_server_pool::ErasureServerPools;
use s3lite_erasure::prelude::Engine as _;
use s3lite_etcd::cmd::Engine as _;
use s3lite_metacache::prelude::Engine as _;
use s3lite_ports::prelude::Engine as _;
use s3lite_service_core::prelude::Engine as _;
use s3lite_types::prelude::Engine as _;
use s3lite_xl_storage::prelude::Engine as _;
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
