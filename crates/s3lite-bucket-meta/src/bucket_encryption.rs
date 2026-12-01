//! PORT OF go-src/cmd/bucket-encryption.go (53 lines)
#![warn(unused_must_use)]
use crate::cmd::{BucketMetaSlot, BucketSSEConfigSys};
use anyhow::Result;
use s3lite_bucket_rules::internal::bucket::encryption as sse;
use s3lite_bucket_rules::internal::http::AMZ_ENCRYPTION_KMS;


// NewBucketSSEConfigSys - Creates the bucket encryption configuration system over the bucket metadata system.
pub fn new_bucket_sse_config_sys(metadata: BucketMetaSlot) -> Box<BucketSSEConfigSys> {
    Box::new(BucketSSEConfigSys { meta: metadata })
}


// validateBucketSSEConfig parses bucket encryption configuration and validates if it is supported by s3.lite.
pub fn validate_bucket_sse_config(r: &mut dyn std::io::Read) -> Result<sse::BucketSSEConfig> {
    let config = sse::parse_bucket_sse_config(r)?;
    if config.algo() == AMZ_ENCRYPTION_KMS {
        let key_id = config.key_id();
        let usable_as_header = !key_id.is_empty()
            && key_id.trim_matches(' ') == key_id
            && http::HeaderValue::from_str(&key_id).is_ok_and(|header| header.to_str().is_ok());
        anyhow::ensure!(usable_as_header, "MasterKeyID contains unsupported characters");
    }
    Ok(config)
}
