use s3lite_types::cmd::rekey_metadata;
use anyhow::Result;
use crate::bucket_config_names::BUCKET_TARGETS_FILE;
use crate::bucket_meta_types::decrypt_bucket_metadata;
use s3lite_crypto::internal::crypto::Type;
use s3lite_host_ports::host::HostPorts;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use std::collections::HashMap;
use s3lite_crypto::internal::crypto::Type as _;
use crate::admin_types;
use s3lite_time::Timestamp;
use crate::internal::crypto;
use crate::internal::kms;
use chrono::{DateTime, Utc};

/// Returns parsed target config. If KMS is configured, remote target is decrypted
pub async fn parse_bucket_target_config(config: HostPorts<'_>, bucket: &str, cdata: &[u8], cmetadata: &[u8]) -> Result<Option<admin_types::BucketTargets>> {
    let mut data: Vec<u8>;
    if cdata.is_empty() {
        return Ok(None);
    }
    data = cdata.to_vec();
    // json := jsoniter.ConfigCompatibleWithStandardLibrary
    if !cmetadata.is_empty() {
        let mut metadata: HashMap<String, String> = serde_json::from_slice(cmetadata)?;
        rekey_metadata(&mut metadata, MetaPrefix::S3lite);
        if crypto::S3.is_encrypted(&metadata) {
            data = decrypt_bucket_metadata(
                config,
                cdata,
                bucket,
                &metadata,
                kms::Context::from([
                    (bucket.to_string(), bucket.to_string()),
                    (BUCKET_TARGETS_FILE.to_string(), BUCKET_TARGETS_FILE.to_string()),
                ]),
            )
            .await?;
        }
    }

    let targets: admin_types::BucketTargets = serde_json::from_slice(&data)?;
    Ok(Some(targets))
}

// time.Parse(time.RFC3339Nano, s) helper
pub fn parse_rfc3339_nano(text: &str) -> Result<Timestamp> {
    Ok(Timestamp(DateTime::parse_from_rfc3339(text)?.with_timezone(&Utc)))
}
