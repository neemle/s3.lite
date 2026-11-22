//! Items lowered out of `cmd/bucket_encryption` so that the crates form a DAG (services split, phase A).

use crate::cmd::BucketMetaSlot;
use crate::cmd::Result;
use s3lite_bucket_rules::internal::bucket::encryption as sse;

// BucketSSEConfigSys - in-memory cache of bucket encryption config
pub struct BucketSSEConfigSys {
    pub meta: BucketMetaSlot,
}

impl BucketSSEConfigSys {
    // Get - gets bucket encryption config for the given bucket.
    pub async fn get_value(&self, bucket: &str) -> Result<Option<sse::BucketSSEConfig>> {
        let (sse_cfg, _) = self.meta.get_sse_config(bucket).await?;
        Ok(Some((*sse_cfg).clone()))
    }
}
