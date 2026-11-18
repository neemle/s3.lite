//! PORT OF go-src/cmd/bucket-encryption.go (53 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::bucket::encryption as sse;

// BucketSSEConfigSys - in-memory cache of bucket encryption config
pub struct BucketSSEConfigSys {
    meta: BucketMetaSlot,
}

// NewBucketSSEConfigSys - Creates the bucket encryption configuration system over the bucket metadata system.
pub fn new_bucket_sse_config_sys(metadata: BucketMetaSlot) -> Box<BucketSSEConfigSys> {
    Box::new(BucketSSEConfigSys { meta: metadata })
}

impl BucketSSEConfigSys {
    // Get - gets bucket encryption config for the given bucket.
    pub async fn get_value(&self, bucket: &str) -> Result<Option<sse::BucketSSEConfig>> {
        let (sse_cfg, _) = self.meta.get_sse_config(bucket).await?;
        Ok(Some((*sse_cfg).clone()))
    }
}

// validateBucketSSEConfig parses bucket encryption configuration and validates if it is supported by s3.lite.
pub fn validate_bucket_sse_config(r: &mut dyn std::io::Read) -> Result<sse::BucketSSEConfig> {
    let enc_config = sse::parse_bucket_sse_config(r)?;

    if enc_config.rules.len() == 1 {
        return Ok(enc_config);
    }

    Err(anyhow!("Unsupported bucket encryption configuration"))
}
