use crate::prelude::*;
use crate::*;
use crate::internal::bucket::object::lock as objectlock;
use std::sync::Arc;
use s3lite_ctx::Ctx;
use crate::internal::bucket::{lifecycle, replication, versioning};

// What the configuration of a bucket says about the versions healing finds in it.
pub struct BucketRules {
    pub(super) versioning: Option<Arc<versioning::Versioning>>,
    pub(super) lifecycle: Option<Arc<lifecycle::Lifecycle>>,
    pub(super) retention: objectlock::Retention,
    pub(super) replication: Option<Arc<replication::Config>>,
}

impl BucketRules {
pub(super) async fn load(erasure_objects: &ErasureObjects, ctx: &Ctx, bucket: &str) -> Result<Self> {
        let mut rules = BucketRules { versioning: None, lifecycle: None, retention: objectlock::Retention::default(), replication: None };
        if erasure_objects.sys().is_meta_bucket(bucket) {
            return Ok(rules);
        }

        let deps = &erasure_objects.deps;
        rules.versioning = Some(Arc::new(deps.buckets.bucket_versioning_sys.get_value(bucket).await?));
        // Check if the current bucket has a configured lifecycle policy
        match deps.ilm.lifecycle_sys().get_value(bucket).await {
            Ok(bucket_lifecycle) => rules.lifecycle = Some(Arc::new(bucket_lifecycle)),
            Err(error) if s3lite_errkit::has(&error, &BucketLifecycleNotFound { bucket: bucket.to_string(), ..Default::default() }) => {}
            Err(error) => return Err(error),
        }
        // Check if bucket is object locked.
        rules.retention = deps.buckets.bucket_object_lock_sys.get_value(bucket).await?;
        rules.replication = get_replication_config(deps.buckets, ctx, bucket).await?.map(Arc::new);
        Ok(rules)
    }
}
