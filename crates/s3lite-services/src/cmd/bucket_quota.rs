//! PORT OF go-src/cmd/bucket-quota.go (144 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::admin_types;
use crate::internal::cachevalue;
use crate::internal::logger;

// BucketQuotaSys - map of bucket and quota configuration.
pub struct BucketQuotaSys {
    pub meta: BucketMetaSlot,
    // The cached cluster usage the hard quota is enforced against.
    pub usage: Arc<cachevalue::Cache<DataUsageInfo>>,
    // The infrastructure slots (the object layer the usage cache loads from).
    pub infra: &'static InfraState,
    // How long one load of the usage from the backend may take.
    pub usage_deadline: Duration,
}

impl BucketQuotaSys {
    // Get - Get quota configuration.
    pub async fn get_value(&self, ctx: &Ctx, bucket_name: &str) -> Result<Option<Arc<admin_types::BucketQuota>>> {
        let (config, _) = self.meta.get_quota_config(ctx, bucket_name).await?;
        Ok(config)
    }
}

// NewBucketQuotaSysOver returns initialized BucketQuotaSys over the given bucket metadata slot and usage cache
pub fn new_bucket_quota_sys_over(metadata: BucketMetaSlot, usage: Arc<cachevalue::Cache<DataUsageInfo>>, infra: &'static InfraState) -> BucketQuotaSys {
    BucketQuotaSys { meta: metadata, usage, infra, usage_deadline: Duration::from_secs(2) }
}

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


impl BucketQuotaSys {
    // Init initialize bucket quota.
    pub fn initialize(&self, obj_api: Option<Arc<dyn ObjectLayer>>) {
        // The cachevalue update fn is ctx-less in this port; the async load is awaited by GetAsync.
        let deadline = self.usage_deadline;
        self.usage.init_once_async(Duration::from_secs(10),
            cachevalue::Opts { return_last_good: true, no_wait: true },
            Arc::new(move || -> futures::future::BoxFuture<'static, Result<DataUsageInfo>> { Box::pin(load_usage_within_deadline(obj_api.clone(), deadline)) }),
        );
    }

    // GetBucketUsageInfo return bucket usage info for a given bucket
    pub async fn get_bucket_usage_info(&self, _ctx: &Ctx, bucket: &str) -> BucketUsageInfo {
        self.initialize(self.infra.object_layer());

        match self.usage.get_async().await {
            Ok(usage_info) => usage_info.buckets_usage.get(bucket).cloned().unwrap_or_default(),
            Err(error) => {
                if !s3lite_ctx::is_deadline_exceeded(&error) && s3lite_errkit::find::<_, OperationTimedOut>(&error).is_none() {
                    internal_log_once_if(&GLOBAL_CONTEXT, anyhow!("unable to retrieve usage information for bucket: {bucket}, no reliable usage value available - quota will not be enforced"), &("bucket-usage-empty-".to_string() + bucket), &[]);
                }
                BucketUsageInfo::default()
            }
        }
    }
}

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

impl BucketQuotaSys {
    pub async fn enforce_quota_hard(&self, ctx: &Ctx, bucket: &str, size: i64) -> Result<()> {
        if size < 0 {
            return Ok(());
        }

        let quota_config = self.get_value(ctx, bucket).await?;

        let quota_size = get_bucket_quota_size(quota_config.as_deref());
        if quota_size > 0 {
            if size as u64 >= quota_size { // check if file size already exceeds the quota
                return Err(BucketQuotaExceeded { bucket: bucket.to_string(), ..Default::default() }.into());
            }

            let bui = self.get_bucket_usage_info(ctx, bucket).await;
            if bui.size > 0 && ((bui.size + size as u64) >= quota_size) {
                return Err(BucketQuotaExceeded { bucket: bucket.to_string(), ..Default::default() }.into());
            }
        }

        Ok(())
    }
}

pub async fn enforce_bucket_quota_hard(buckets: &BucketsState, ctx: &Ctx, bucket: &str, size: i64) -> Result<()> {
    match buckets.bucket_quota_sys.as_ref() {
        None => Ok(()),
        Some(quota_sys) => quota_sys.enforce_quota_hard(ctx, bucket, size).await,
    }
}

// Loads the cluster usage from the backend, giving up after the deadline.
async fn load_usage_within_deadline(obj_api: Option<Arc<dyn ObjectLayer>>, deadline: Duration) -> Result<DataUsageInfo> {
    let Some(obj_api) = obj_api else {
        return Err(PeerError::ServerNotInitialized.into());
    };
    let ctx = Ctx::background();
    tokio::time::timeout(deadline, load_data_usage_from_backend(&ctx.to_token(), obj_api))
        .await
        .unwrap_or_else(|_| Err(anyhow::Error::from(s3lite_ctx::CtxError::DeadlineExceeded)))
}
