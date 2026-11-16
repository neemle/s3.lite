//! PORT OF go-src/cmd/bucket-quota.go (144 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use once_cell::sync::Lazy;
use crate::vendor::json;
use crate::vendor::errors;
use crate::madmin;
use crate::internal::cachevalue;
use crate::internal::logger;

// BucketQuotaSys - map of bucket and quota configuration.
pub struct BucketQuotaSys {
    pub meta: BucketMetaSlot,
    // The cached cluster usage the hard quota is enforced against.
    pub usage: Arc<cachevalue::Cache<DataUsageInfo>>,
}

impl BucketQuotaSys {
    // Get - Get quota configuration.
    pub async fn Get(&self, ctx: &Ctx, bucketName: &str) -> Result<Option<Arc<madmin::BucketQuota>>> {
        let (cfg, _) = self.meta.GetQuotaConfig(ctx, bucketName).await?;
        Ok(cfg)
    }
}

// NewBucketQuotaSysOver returns initialized BucketQuotaSys over the given bucket metadata slot and usage cache
pub fn NewBucketQuotaSysOver(meta: BucketMetaSlot, usage: Arc<cachevalue::Cache<DataUsageInfo>>) -> BucketQuotaSys {
    BucketQuotaSys { meta, usage }
}

// NewBucketQuotaSys - creates the quota system, reading through the bucket metadata system of the process.
pub fn NewBucketQuotaSys() -> BucketQuotaSys {
    NewBucketQuotaSysOver(&app().buckets.bucket_metadata_sys, app().buckets.bucket_storage_cache.clone())
}

// getBucketQuotaSize returns the effective enforced hard-quota size.
pub fn getBucketQuotaSize(quota: Option<&madmin::BucketQuota>) -> u64 {
    if quota.is_none() || quota.unwrap().Type != madmin::HardQuota {
        return 0;
    }
    let quota = quota.unwrap();
    if quota.Size > 0 {
        return quota.Size;
    }
    quota.Quota
}


impl BucketQuotaSys {
    // Init initialize bucket quota.
    pub fn Init(&self, objAPI: Option<Arc<dyn ObjectLayer>>) {
        // The cachevalue update fn is ctx-less in this port; the async load is awaited by GetAsync.
        self.usage.InitOnceAsync(Duration::from_secs(10),
            cachevalue::Opts { ReturnLastGood: true, NoWait: true },
            Arc::new(move || -> futures::future::BoxFuture<'static, Result<DataUsageInfo>> {
                let objAPI = objAPI.clone();
                Box::pin(async move {
                    if objAPI.is_none() {
                        return Err(PeerError::ServerNotInitialized.into());
                    }
                    let objAPI = objAPI.unwrap();
                    let ctx = Ctx::background();
                    // ctx with 2s timeout
                    match tokio::time::timeout(Duration::from_secs(2), loadDataUsageFromBackend(&ctx.to_token(), objAPI)).await {
                        Ok(r) => r,
                        Err(_) => Err(anyhow::Error::from(s3lite_ctx::CtxError::DeadlineExceeded)),
                    }
                })
            }),
        );
    }

    // GetBucketUsageInfo return bucket usage info for a given bucket
    pub async fn GetBucketUsageInfo(&self, ctx: &Ctx, bucket: &str) -> BucketUsageInfo {
        self.Init(newObjectLayerFn());

        // TODO(port): Go returns (dui, err) with both populated (ReturnLastGood)
        let (dui, err) = match self.usage.GetAsync().await {
            Ok(d) => (d, None),
            Err(e) => (DataUsageInfo::default(), Some(e)),
        };
        if let Some(err) = &err {
            if !s3lite_ctx::is_deadline_exceeded(err) && s3lite_errkit::find::<_, OperationTimedOut>(&err).is_none() {
                if dui.BucketsUsage.len() > 0 {
                    internalLogOnceIf(&GlobalContext, anyhow!("unable to retrieve usage information for bucket: {}, relying on older value cached in-memory: err({})", bucket, err), &("bucket-usage-cache-".to_string() + bucket), &[]);
                } else {
                    internalLogOnceIf(&GlobalContext, anyhow!("unable to retrieve usage information for bucket: %s, no reliable usage value available - quota will not be enforced"), &("bucket-usage-empty-".to_string() + bucket), &[]);
                }
            }
        }

        if dui.BucketsUsage.len() > 0 {
            if let Some(bui) = dui.BucketsUsage.get(bucket) {
                return bui.clone();
            }
        }
        BucketUsageInfo::default()
    }
}

// parseBucketQuota parses BucketQuota from json
// TODO(port): Go returns (quotaCfg, err) with both populated; Rust returns Result<BucketQuota>.
pub fn parseBucketQuota(bucket: &str, data: &[u8]) -> Result<madmin::BucketQuota> {
    let mut quotaCfg = madmin::BucketQuota::default();
    json::UnmarshalInto(data, &mut quotaCfg)?;
    if !quotaCfg.IsValid() {
        if quotaCfg.Type == "fifo" {
            internalLogIf(&GlobalContext, anyhow!("Detected older 'fifo' quota config, 'fifo' feature is removed and not supported anymore. Please clear your quota configs using 'mc quota clear alias/bucket' and use 'mc ilm add' for expiration of objects"), &[logger::WarningKind]);
            return Err(anyhow!("invalid quota type 'fifo'"));
        }
        return Err(anyhow!("Invalid quota config {:#?}", quotaCfg));
    }
    Ok(quotaCfg)
}

impl BucketQuotaSys {
    pub async fn enforceQuotaHard(&self, ctx: &Ctx, bucket: &str, size: i64) -> Result<()> {
        if size < 0 {
            return Ok(());
        }

        let q = self.Get(ctx, bucket).await?;

        let quotaSize = getBucketQuotaSize(q.as_deref());
        if quotaSize > 0 {
            if size as u64 >= quotaSize { // check if file size already exceeds the quota
                return Err(BucketQuotaExceeded { Bucket: bucket.to_string(), ..Default::default() }.into());
            }

            let bui = self.GetBucketUsageInfo(ctx, bucket).await;
            if bui.Size > 0 && ((bui.Size + size as u64) >= quotaSize) {
                return Err(BucketQuotaExceeded { Bucket: bucket.to_string(), ..Default::default() }.into());
            }
        }

        Ok(())
    }
}

pub async fn enforceBucketQuotaHard(ctx: &Ctx, bucket: &str, size: i64) -> Result<()> {
    if app().buckets.bucket_quota_sys.is_none() {
        return Ok(());
    }
    app().buckets.bucket_quota_sys.as_ref().unwrap().enforceQuotaHard(ctx, bucket, size).await
}
