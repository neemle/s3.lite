//! PORT OF go-src/cmd/bucket-encryption.go (53 lines)
#![warn(unused_must_use)]
use s3lite_service_core::cmd::BucketMetaSlot;
use s3lite_service_core::cmd::BucketSSEConfigSys;
use s3lite_service_core::cmd::Result;
use anyhow::anyhow;
use s3lite_bucket_rules::internal::bucket::encryption as sse;


// NewBucketSSEConfigSys - Creates the bucket encryption configuration system over the bucket metadata system.
pub fn new_bucket_sse_config_sys(metadata: BucketMetaSlot) -> Box<BucketSSEConfigSys> {
    Box::new(BucketSSEConfigSys { meta: metadata })
}


// validateBucketSSEConfig parses bucket encryption configuration and validates if it is supported by s3.lite.
pub fn validate_bucket_sse_config(r: &mut dyn std::io::Read) -> Result<sse::BucketSSEConfig> {
    let enc_config = sse::parse_bucket_sse_config(r)?;

    if enc_config.rules.len() == 1 {
        return Ok(enc_config);
    }

    Err(anyhow!("Unsupported bucket encryption configuration"))
}
