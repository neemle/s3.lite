//! PORT OF go-src/cmd/bucket-quota.go (144 lines)
#![warn(unused_must_use)]
use s3lite_service_core::cmd::{BucketQuotaQueries, buckets, infra};
use crate::Engine as _;
use s3lite_etcd::cmd::Engine as _;
use s3lite_ports::prelude::Engine as _;
use s3lite_service_core::prelude::Engine as _;
use s3lite_types::prelude::Engine as _;
use s3lite_xl_storage::prelude::Engine as _;
use std::sync::Arc;
use crate::cmd::BucketMetaSlot;
use crate::cmd::BucketQuotaSys;
use s3lite_types::cmd::DataUsageInfo;
use std::time::Duration;
use anyhow::Result;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::cachevalue;



// NewBucketQuotaSysOver returns initialized BucketQuotaSys over the given bucket metadata slot and usage cache
pub fn new_bucket_quota_sys_over(metadata: BucketMetaSlot, usage: Arc<cachevalue::Cache<DataUsageInfo>>, infra: &'static InfraState) -> BucketQuotaSys {
    BucketQuotaSys { meta: metadata, usage, infra, usage_deadline: Duration::from_secs(2) }
}






pub async fn enforce_bucket_quota_hard(buckets: &BucketsState, ctx: &Ctx, bucket: &str, size: i64) -> Result<()> {
    match buckets.bucket_quota_sys.as_ref() {
        None => Ok(()),
        Some(quota_sys) => quota_sys.enforce_quota_hard(ctx, bucket, size).await,
    }
}

