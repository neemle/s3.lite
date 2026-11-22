//! Items lowered out of `cmd/bucket_quota` so that the crates form a DAG (services split, phase A).

use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use anyhow::Result;
use anyhow::anyhow;
use crate::cmd::internal_log_if;
use s3lite_admin_types as admin_types;
use crate::internal::logger;

// parseBucketQuota parses BucketQuota from json
// TODO(port): Go returns (quotaCfg, err) with both populated; Rust returns Result<BucketQuota>.
pub fn parse_bucket_quota(_bucket: &str, data: &[u8]) -> Result<admin_types::BucketQuota> {
    let quota_cfg: admin_types::BucketQuota = serde_json::from_slice(data)?;
    if !quota_cfg.is_valid() {
        if quota_cfg.type_ == "fifo" {
            internal_log_if(&GLOBAL_CONTEXT, anyhow!("Detected older 'fifo' quota config, 'fifo' feature is removed and not supported anymore. Please clear your quota configs using 'mc quota clear alias/bucket' and use 'mc ilm add' for expiration of objects"), &[logger::WARNING_KIND]);
            return Err(anyhow!("invalid quota type 'fifo'"));
        }
        return Err(anyhow!("Invalid quota config {quota_cfg:#?}"));
    }
    Ok(quota_cfg)
}
