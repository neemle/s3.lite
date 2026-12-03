//! The resident bucket configurations a replication decision reads: the replication config and the remote targets
//! of a bucket. Everything else the metadata hub offers is out of reach on purpose, so a test that asks for it fails.
use crate::admin_types;
use crate::domain::policy;
use crate::internal::bucket::{cors, encryption, lifecycle, object::lock, replication, versioning};
use crate::internal::event;
use crate::prelude::*;
use crate::s3_client::pkg::tags;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_time::Timestamp;
use std::collections::HashMap;

/// The bucket configurations of a test: only the ones a replication decision actually reads answer.
#[derive(Default)]
pub(super) struct BucketConfigs {
    /// The replication config of each bucket.
    pub(super) replication: HashMap<String, replication::Config>,
    /// The remote targets of each bucket.
    pub(super) targets: HashMap<String, admin_types::BucketTargets>,
    /// The buckets whose configuration cannot be read.
    pub(super) unreadable: Vec<String>,
}

s3lite_service_core::impl_hub_any!(BucketConfigs);

impl BucketConfigs {
    /// A bucket with one replication rule that selects everything and replicates deletes.
    pub(super) fn with_replication(bucket: &str, config: replication::Config) -> Self {
        Self { replication: HashMap::from([(bucket.to_string(), config)]), ..Default::default() }
    }

    fn unreadable(&self, bucket: &str) -> bool {
        self.unreadable.iter().any(|name| name == bucket)
    }
}

#[async_trait::async_trait]
impl BucketConfigDocuments for BucketConfigs {
    async fn get_bucket_policy(&self, _: &str) -> Result<(Arc<policy::BucketPolicy>, Timestamp)> {
        panic!("replication does not read the bucket policy document")
    }
    async fn get_tagging_config(&self, _: &str) -> Result<(Arc<tags::Tags>, Timestamp)> {
        panic!("replication does not read the tags of a bucket")
    }
    async fn get_sse_config(&self, _: &str) -> Result<(Arc<encryption::BucketSSEConfig>, Timestamp)> {
        panic!("replication does not read the encryption of a bucket")
    }
    async fn get_cors_config_xml(&self, _: &str) -> Result<(Vec<u8>, Timestamp)> {
        panic!("replication does not read CORS")
    }
    fn get_resident_cors_config(&self, _: &str) -> Result<(Arc<cors::Config>, Timestamp)> {
        panic!("replication does not read CORS")
    }
}

#[async_trait::async_trait]
impl BucketConfigRules for BucketConfigs {
    async fn get_lifecycle_config(&self, _: &str) -> Result<(Arc<lifecycle::Lifecycle>, Timestamp)> {
        panic!("replication does not read the lifecycle rules of a bucket")
    }
    async fn get_notification_config(&self, _: &str) -> Result<Option<Arc<event::Config>>> {
        panic!("replication does not read the notification rules of a bucket")
    }
    async fn get_object_lock_config(&self, _: &str) -> Result<(Arc<lock::Config>, Timestamp)> {
        panic!("replication does not read the object lock of a bucket")
    }
    async fn get_versioning_config(&self, _: &str) -> Result<(Option<Arc<versioning::Versioning>>, Timestamp)> {
        panic!("replication asks the versioning system, not the bucket metadata")
    }
    async fn get_quota_config(&self, _: &Ctx, _: &str) -> Result<(Option<Arc<admin_types::BucketQuota>>, Timestamp)> {
        panic!("replication does not read the quota of a bucket")
    }
}

#[async_trait::async_trait]
impl BucketReplicationSources for BucketConfigs {
    async fn get_replication_config(&self, _: &Ctx, bucket: &str) -> Result<(Arc<replication::Config>, Timestamp)> {
        if self.unreadable(bucket) {
            return Err(StorageError::FileCorrupt.into());
        }
        self.replication.get(bucket).cloned().map(|config| (Arc::new(config), Timestamp::default())).ok_or_else(|| {
            BucketReplicationConfigNotFound { bucket: bucket.to_string(), ..Default::default() }.into()
        })
    }
    async fn get_bucket_targets_config(&self, bucket: &str) -> Result<Arc<admin_types::BucketTargets>> {
        if self.unreadable(bucket) {
            return Err(StorageError::FileCorrupt.into());
        }
        self.targets.get(bucket).cloned().map(Arc::new).ok_or_else(|| {
            BucketRemoteTargetNotFound { bucket: bucket.to_string(), ..Default::default() }.into()
        })
    }
    async fn get_config_from_disk(&self, _: &Ctx, _: &str) -> Result<BucketMetadata> {
        panic!("the resident configuration of a bucket is served from memory")
    }
    async fn created_at(&self, _: &str) -> Result<Timestamp> {
        panic!("replication does not ask when a bucket was created")
    }
}

#[async_trait::async_trait]
impl BucketConfigUpdates for BucketConfigs {
    async fn update(&self, _: &Ctx, _: &str, _: &str, _: Vec<u8>) -> Result<Timestamp> {
        panic!("these tests never write a bucket configuration")
    }
    async fn delete(&self, _: &Ctx, _: &str, _: &str) -> Result<Timestamp> {
        panic!("these tests never delete a bucket configuration")
    }
    async fn update_and_parse_metadata(&self, _: &Ctx, _: BucketConfigChange<'_>) -> (BucketMetadataUpdate, Option<Error>) {
        panic!("these tests never change a bucket configuration")
    }
    async fn update_expiry_lc_config(&self, _: &Ctx, _: &str, _: Option<&str>, _: Timestamp) -> Result<()> {
        panic!("these tests never change the lifecycle rules")
    }
}

#[async_trait::async_trait]
impl BucketMetadataStore for BucketConfigs {
    async fn save_metadata(&self, _: &Ctx, _: &Arc<dyn ObjectLayer>, _: &mut BucketMetadata) -> Result<()> {
        panic!("these tests never write bucket metadata")
    }
    fn set(&self, _: &str, _: BucketMetadata) {
        panic!("these tests never overwrite bucket metadata")
    }
    fn get_value(&self, bucket: &str) -> (BucketMetadata, Result<()>) {
        (BucketMetadata { name: bucket.to_string(), ..Default::default() }, Ok(()))
    }
}

#[async_trait::async_trait]
impl BucketMetadataRegistry for BucketConfigs {
    async fn initialize(self: Arc<Self>, _: &Ctx, _: Vec<String>, _: Option<Arc<dyn ObjectLayer>>) -> Result<()> {
        panic!("these tests do not initialize the metadata cache")
    }
    fn initialized(&self) -> bool {
        true
    }
    fn remove_entries(&self, _: &[String]) {
        panic!("these tests do not remove a bucket from the cache")
    }
    fn count(&self) -> usize {
        self.replication.len()
    }
}

#[async_trait::async_trait]
impl BucketMetadataRefresh for BucketConfigs {
    fn reset(&self) {}
}

/// The process state of a bucket whose replication config is the one given.
pub(super) fn with_bucket_configs(app: &'static AppState, configs: BucketConfigs) {
    app.buckets.bucket_metadata_sys.svc_set(Some(Arc::new(configs) as Arc<dyn BucketMetadataHandle>));
}