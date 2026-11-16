//! PORT OF go-src/cmd/bucket-encryption.go (53 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::bucket::encryption as sse;

// BucketSSEConfigSys - in-memory cache of bucket encryption config
#[derive(Debug, Clone, Default)]
pub struct BucketSSEConfigSys {}

// NewBucketSSEConfigSys - Creates an empty in-memory bucket encryption configuration cache
pub fn NewBucketSSEConfigSys() -> Box<BucketSSEConfigSys> {
    Box::new(BucketSSEConfigSys {})
}

impl BucketSSEConfigSys {
    // Get - gets bucket encryption config for the given bucket.
    pub async fn Get(&self, bucket: &str) -> Result<Option<sse::BucketSSEConfig>> {
        let (sseCfg, _) = app().buckets.bucket_metadata_sys.GetSSEConfig(bucket).await?;
        Ok(Some((*sseCfg).clone()))
    }
}

// validateBucketSSEConfig parses bucket encryption configuration and validates if it is supported by s3.lite.
pub fn validateBucketSSEConfig(r: &mut dyn std::io::Read) -> Result<sse::BucketSSEConfig> {
    let encConfig = sse::ParseBucketSSEConfig(r)?;

    if encConfig.Rules.len() == 1 {
        return Ok(encConfig);
    }

    Err(anyhow!("Unsupported bucket encryption configuration"))
}
