use super::*;
use crate::domain::policy;
use crate::internal::bucket::{cors, encryption, lifecycle, object::lock, replication, versioning};
use crate::prelude::{Error, Result};
use crate::s3_client::pkg::tags;
use s3lite_time::Timestamp;

pub(crate) fn install(set: &ErasureObjects, lifecycle: Option<lifecycle::Lifecycle>) {
    install_with_lock(set, lifecycle, false);
}

pub(crate) fn install_with_lock(set: &ErasureObjects, lifecycle: Option<lifecycle::Lifecycle>, lock_enabled: bool) {
    let buckets = set.deps.buckets;
    buckets
        .bucket_metadata_sys
        .svc_set(Some(Arc::new(BucketRules { lifecycle, failure: None, replication_failure: None })));
    buckets
        .bucket_object_lock_sys
        .svc_set(Some(Arc::new(BucketRetention { lock_enabled, failure: None })));
    let system = new_lifecycle_sys_over(&buckets.bucket_metadata_sys, set.deps.tele, set.deps.host);
    set.deps.ilm.set_lifecycle_sys(Arc::from(system));
}

/// The retention of the bucket cannot be read: the lock port answers with this storage reason.
pub(crate) fn install_failing_lock(set: &ErasureObjects, failure: StorageError) {
    let buckets = set.deps.buckets;
    buckets
        .bucket_metadata_sys
        .svc_set(Some(Arc::new(BucketRules { lifecycle: None, failure: None, replication_failure: None })));
    buckets
        .bucket_object_lock_sys
        .svc_set(Some(Arc::new(BucketRetention { lock_enabled: false, failure: Some(failure) })));
    let system = new_lifecycle_sys_over(&buckets.bucket_metadata_sys, set.deps.tele, set.deps.host);
    set.deps.ilm.set_lifecycle_sys(Arc::from(system));
}

/// The replication configuration of the bucket cannot be read: the bucket answers with this storage reason.
pub(crate) fn install_failing_replication(set: &ErasureObjects, failure: StorageError) {
    let buckets = set.deps.buckets;
    buckets
        .bucket_metadata_sys
        .svc_set(Some(Arc::new(BucketRules { lifecycle: None, failure: None, replication_failure: Some(failure) })));
    buckets
        .bucket_object_lock_sys
        .svc_set(Some(Arc::new(BucketRetention { lock_enabled: false, failure: None })));
    let system = new_lifecycle_sys_over(&buckets.bucket_metadata_sys, set.deps.tele, set.deps.host);
    set.deps.ilm.set_lifecycle_sys(Arc::from(system));
}

/// The lifecycle lookup of the bucket answers with this storage reason instead of any rules.
pub(crate) fn install_failing(set: &ErasureObjects, failure: StorageError) {
    let buckets = set.deps.buckets;
    buckets
        .bucket_metadata_sys
        .svc_set(Some(Arc::new(BucketRules { lifecycle: None, failure: Some(failure), replication_failure: None })));
    buckets
        .bucket_object_lock_sys
        .svc_set(Some(Arc::new(BucketRetention { lock_enabled: false, failure: None })));
    let system = new_lifecycle_sys_over(&buckets.bucket_metadata_sys, set.deps.tele, set.deps.host);
    set.deps.ilm.set_lifecycle_sys(Arc::from(system));
}

struct BucketRules {
    lifecycle: Option<lifecycle::Lifecycle>,
    // A storage outage while the bucket configuration is read, reported as it is.
    failure: Option<StorageError>,
    // The same outage for one configuration only: the replication of the bucket.
    replication_failure: Option<StorageError>,
}
struct BucketRetention {
    lock_enabled: bool,
    // The bucket configuration store fails while the retention of the bucket is read.
    failure: Option<StorageError>,
}

s3lite_service_core::impl_hub_any!(BucketRules, BucketRetention);

#[async_trait::async_trait]
impl BucketObjectLockQueries for BucketRetention {
    async fn get_value(&self, bucket: &str) -> Result<lock::Retention> {
        assert_eq!(bucket, "reports");
        if let Some(failure) = self.failure {
            return Err(failure.into());
        }
        Ok(lock::Retention {
            lock_enabled: self.lock_enabled,
            ..Default::default()
        })
    }
}

#[async_trait::async_trait]
impl BucketConfigRules for BucketRules {
    async fn get_lifecycle_config(&self, bucket: &str) -> Result<(Arc<lifecycle::Lifecycle>, Timestamp)> {
        assert_eq!(bucket, "reports");
        if let Some(failure) = self.failure {
            return Err(failure.into());
        }
        let rules = self.lifecycle.clone().ok_or_else(|| BucketLifecycleNotFound {
            bucket: bucket.to_string(),
            ..Default::default()
        })?;
        Ok((Arc::new(rules), Timestamp::default()))
    }

    async fn get_notification_config(&self, _: &str) -> Result<Option<Arc<internal::event::Config>>> {
        panic!("expiry does not read notification rules")
    }
    async fn get_object_lock_config(&self, _: &str) -> Result<(Arc<lock::Config>, Timestamp)> {
        panic!("expiry reads default retention through the lock port")
    }
    async fn get_versioning_config(&self, _: &str) -> Result<(Option<Arc<versioning::Versioning>>, Timestamp)> {
        panic!("expiry receives versioning from the caller")
    }
    async fn get_quota_config(&self, _: &Ctx, _: &str) -> Result<(Option<Arc<admin_types::BucketQuota>>, Timestamp)> {
        panic!("expiry does not read quota")
    }
}

#[async_trait::async_trait]
impl BucketReplicationSources for BucketRules {
    async fn get_replication_config(&self, _: &Ctx, bucket: &str) -> Result<(Arc<replication::Config>, Timestamp)> {
        assert_eq!(bucket, "reports");
        if let Some(failure) = self.replication_failure {
            return Err(failure.into());
        }
        Err(BucketReplicationConfigNotFound {
            bucket: bucket.into(),
            ..Default::default()
        }
        .into())
    }
    async fn get_bucket_targets_config(&self, _: &str) -> Result<Arc<admin_types::BucketTargets>> {
        panic!("expiry does not read targets when replication is disabled")
    }
    async fn get_config_from_disk(&self, _: &Ctx, _: &str) -> Result<BucketMetadata> {
        panic!("expiry reads the installed rules")
    }
    async fn created_at(&self, _: &str) -> Result<Timestamp> {
        panic!("expiry evaluates the object age")
    }
}

#[async_trait::async_trait]
impl BucketConfigDocuments for BucketRules {
    async fn get_bucket_policy(&self, _: &str) -> Result<(Arc<policy::BucketPolicy>, Timestamp)> {
        panic!("expiry does not read the access policy")
    }
    async fn get_tagging_config(&self, _: &str) -> Result<(Arc<tags::Tags>, Timestamp)> {
        panic!("expiry uses object tags")
    }
    async fn get_sse_config(&self, _: &str) -> Result<(Arc<encryption::BucketSSEConfig>, Timestamp)> {
        panic!("expiry does not decrypt objects")
    }
    async fn get_cors_config_xml(&self, _: &str) -> Result<(Vec<u8>, Timestamp)> {
        panic!("expiry does not serve HTTP")
    }
    fn get_resident_cors_config(&self, _: &str) -> Result<(Arc<cors::Config>, Timestamp)> {
        panic!("expiry does not serve HTTP")
    }
}

#[async_trait::async_trait]
impl BucketConfigUpdates for BucketRules {
    async fn update(&self, _: &Ctx, _: &str, _: &str, _: Vec<u8>) -> Result<Timestamp> {
        panic!("expiry leaves bucket configuration intact")
    }
    async fn delete(&self, _: &Ctx, _: &str, _: &str) -> Result<Timestamp> {
        panic!("expiry leaves bucket configuration intact")
    }
    async fn update_and_parse_metadata(
        &self,
        _: &Ctx,
        _: BucketConfigChange<'_>,
    ) -> (BucketMetadataUpdate, Option<Error>) {
        panic!("expiry leaves bucket configuration intact")
    }
    async fn update_expiry_lc_config(&self, _: &Ctx, _: &str, _: Option<&str>, _: Timestamp) -> Result<()> {
        panic!("expiry leaves bucket configuration intact")
    }
}

#[async_trait::async_trait]
impl BucketMetadataStore for BucketRules {
    async fn save_metadata(&self, _: &Ctx, _: &Arc<dyn ObjectLayer>, _: &mut BucketMetadata) -> Result<()> {
        panic!("expiry only deletes object versions")
    }
    fn set(&self, _: &str, _: BucketMetadata) {
        panic!("expiry does not change the metadata cache")
    }
    fn get_value(&self, _: &str) -> (BucketMetadata, Result<()>) {
        panic!("expiry uses the parsed rules")
    }
}

#[async_trait::async_trait]
impl BucketMetadataRegistry for BucketRules {
    async fn initialize(self: Arc<Self>, _: &Ctx, _: Vec<String>, _: Option<Arc<dyn ObjectLayer>>) -> Result<()> {
        panic!("the test installs the bucket rules before expiry")
    }
    fn initialized(&self) -> bool {
        true
    }
    fn remove_entries(&self, _: &[String]) {
        panic!("expiry does not remove buckets")
    }
    fn count(&self) -> usize {
        1
    }
}

impl BucketMetadataRefresh for BucketRules {
    fn reset(&self) {
        panic!("the test owns the bucket rules")
    }
}
