use crate::prelude::*;
use crate::*;
use crate::internal::bucket::object::lock as objectlock;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use crate::internal::bucket::{lifecycle, replication, versioning};
use crate::erasure_server_pool_migration::evaluated_version::EvaluatedVersion;

// BucketPolicy is the versioning, lifecycle, lock and replication configuration of a bucket, with which a walk of a
// pool that is being emptied (decommission or rebalance) decides what ILM does with a version.
pub struct BucketPolicy {
    bucket: String,
    pub versioning: Option<versioning::Versioning>,
    pub lifecycle: Option<Arc<lifecycle::Lifecycle>>,
    pub lifecycle_updated_at: Timestamp,
    retention: objectlock::Retention,
    replication: Option<replication::Config>,
}

impl BucketPolicy {
pub async fn load(pools: &ErasureServerPools, ctx: &Ctx, bucket: &str) -> Result<BucketPolicy> {
        let mut policy = BucketPolicy { bucket: bucket.to_string(), versioning: None, lifecycle: None, lifecycle_updated_at: Timestamp::default(), retention: objectlock::Retention::default(), replication: None };
        if bucket == pools.sys().meta() {
            return Ok(policy);
        }
        policy.versioning = Some(pools.deps.buckets.bucket_versioning_sys.get_value(bucket).await?);

        // Check if the current bucket has a configured lifecycle policy
        match pools.deps.buckets.bucket_metadata_sys.get_lifecycle_config(bucket).await {
            Ok((lifecycle_config, updated_at)) => {
                policy.lifecycle = Some(lifecycle_config);
                policy.lifecycle_updated_at = updated_at;
            }
            Err(err) if s3lite_errkit::has(&err, &BucketLifecycleNotFound { bucket: bucket.to_string(), ..Default::default() }) => {}
            Err(err) => return Err(err),
        }

        // Check if bucket is object locked.
        policy.retention = pools.deps.buckets.bucket_object_lock_sys.get_value(bucket).await?;

        policy.replication = get_replication_config(pools.deps.buckets, ctx, bucket).await?;
        Ok(policy)
    }

// Evaluates the lifecycle rules on the version, after loading the tier history of its key; none without a
    // lifecycle configuration.
    pub async fn evaluate(&self, pools: &Arc<ErasureServerPools>, ctx: &Ctx, version: &FileInfo, history: &mut MigrationHistory) -> Option<EvaluatedVersion> {
        let lifecycle_config = self.lifecycle.as_ref()?;
        let (bucket, object) = (self.bucket.as_str(), version.name.as_str());
        history.load_tier(ctx, pools, bucket, object).await;
        let versioned = self.versioning.as_ref().is_some_and(|versioning| versioning.versioned(object));
        let object_info = version.to_object_info(&HostDecrypter(pools.deps.host), bucket, object, versioned);
        let event = eval_action_from_lifecycle(ctx, (**lifecycle_config).clone(), self.retention.clone(), self.replication.as_ref(), object_info.clone()).await;
        Some(EvaluatedVersion { event, object_info, versioned })
    }
}
