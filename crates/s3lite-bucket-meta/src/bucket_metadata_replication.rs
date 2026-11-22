//! PORT OF go-src/cmd/bucket-metadata-replication.go (335 lines)
#![warn(unused_must_use)]
use s3lite_service_core::cmd::REPLICATED_BUCKET_CONFIGS;
use anyhow::Result;
use s3lite_service_core::cmd::canonical_policy_key;
use s3lite_service_core::cmd::canonical_text;
use s3lite_service_core::cmd::replicated_bucket_config;
use s3lite_time::Timestamp;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::gojson;
use s3lite_s3client::pkg::tags;
use s3lite_bucket_rules::internal::bucket::encryption as bucketsse;
use s3lite_bucket_rules::internal::bucket::object::lock as objectlock;
use s3lite_bucket_rules::internal::bucket::versioning;
use s3lite_policy::domain::policy;






// A parsed policy still contains map-backed sets with nondeterministic Marshal
// order. Sort every set array recursively, including statements and conditions.
// The value keeps integers as they are (serde_json holds them as i64 or u64).
pub fn canonical_bucket_policy_json(data: &[u8]) -> Result<Option<Vec<u8>>> {
    let data = data.trim_ascii();
    if data.is_empty() {
        return Ok(None);
    }
    let value: serde_json::Value = serde_json::from_slice(data)?;
    Ok(Some(canonical_text(&value).into_bytes()))
}



// Encode the validated policy fields explicitly: BPStatement's required
// Action/Resource tags otherwise try to marshal empty sets for the supported
// NotAction/NotResource alternatives. This stays within the existing schema.
pub fn canonical_bucket_policy(config: &policy::BucketPolicy) -> Result<Option<Vec<u8>>> {
    Ok(canonical_policy_key(config))
}














pub fn rebase_bucket_config_defaults(metadata: &mut BucketMetadata, old_created: Timestamp) {
    if metadata.created.is_equal(old_created) {
        return;
    }
    // These six fields alone use Created to distinguish a baseline from a
    // tombstone. Preserve actual source times when adopting an existing bucket.
    let created = metadata.created;
    for file in REPLICATED_BUCKET_CONFIGS.iter() {
        let (_, at) = replicated_bucket_config(metadata, file);
        let at = at.unwrap();
        if at.is_zero() || at.is_equal(old_created) {
            *at = created;
        }
    }
}
