//! Items lowered out of `cmd/bucket_quota` so that the crates form a DAG (services split, phase A).

use s3lite_admin_types as admin_types;

// getBucketQuotaSize returns the effective enforced hard-quota size.
pub fn get_bucket_quota_size(quota: Option<&admin_types::BucketQuota>) -> u64 {
    let Some(quota) = quota.filter(|candidate| candidate.type_ == admin_types::HARD_QUOTA) else {
        return 0;
    };
    if quota.size > 0 {
        return quota.size;
    }
    quota.quota
}
