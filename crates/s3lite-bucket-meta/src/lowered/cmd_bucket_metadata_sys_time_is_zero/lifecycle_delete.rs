use anyhow::Result;
use s3lite_time::Timestamp;
use s3lite_bucket_rules::internal::bucket::lifecycle;

pub fn lifecycle_delete_config(current: &[u8]) -> Result<Vec<u8>> {
    let expiry_rule_removed = !current.is_empty() && lifecycle::Lifecycle::unmarshal_xml_bytes(current)?
        .rules
        .iter()
        .any(|rule| !rule.expiration.is_null() || !rule.noncurrent_version_expiration.is_null());
    if !expiry_rule_removed {
        return Ok(Vec::new());
    }
    lifecycle::Lifecycle { expiry_updated_at: Some(Timestamp::now()), ..Default::default() }.marshal_xml_bytes()
}
