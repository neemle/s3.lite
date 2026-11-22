//! PORT OF go-src/cmd/bucket-metadata-replication.go (335 lines)
#![warn(unused_must_use)]
use s3lite_service_core::cmd::Result;
use s3lite_service_core::cmd::canonical_text;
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

















