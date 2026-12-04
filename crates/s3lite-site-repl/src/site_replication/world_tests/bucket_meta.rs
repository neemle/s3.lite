//! The bucket metadata system as site replication sees it: the stored records, and every write it makes recorded.
use crate::prelude::Result;
use crate::*;
use anyhow::anyhow;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

/// What the system answered for the replication configuration of a bucket.
#[derive(Clone)]
pub(crate) enum ReplicationAnswer {
    Config(crate::internal::bucket::replication::Config),
    NotConfigured,
    Failing,
}

/// One write site replication made.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Write {
    Update { bucket: String, file: String, data: Vec<u8> },
    Delete { bucket: String, file: String },
    Parsed { bucket: String, file: String, data: Vec<u8>, at: Option<Timestamp> },
    ExpiryRules { bucket: String, rules: Option<String>, at: Timestamp },
    Saved { bucket: String },
}

#[derive(Default)]
pub(crate) struct FakeBucketMeta {
    pub(crate) metadata: Mutex<HashMap<String, BucketMetadata>>,
    pub(crate) writes: Mutex<Vec<Write>>,
    pub(crate) replication: Mutex<Option<ReplicationAnswer>>,
    pub(crate) lifecycle: Mutex<Option<(crate::internal::bucket::lifecycle::Lifecycle, Timestamp)>>,
    failing: Mutex<HashSet<&'static str>>,
    disk_failing: Mutex<bool>,
}

s3lite_service_core::impl_hub_any!(FakeBucketMeta);

impl FakeBucketMeta {
    pub(crate) fn store(&self, metadata: BucketMetadata) {
        self.metadata.lock().unwrap().insert(metadata.name.clone(), metadata);
    }

    /// The named write (`update`, `delete`, `parsed`, `expiry`, `save`) is refused while this is set.
    pub(crate) fn refuse(&self, write: &'static str) {
        self.failing.lock().unwrap().insert(write);
    }

    /// Reading the record from the drives fails with something other than "not found".
    pub(crate) fn unreadable(&self) {
        *self.disk_failing.lock().unwrap() = true;
    }

    pub(crate) fn writes(&self) -> Vec<Write> {
        self.writes.lock().unwrap().clone()
    }

    fn check(&self, write: &'static str) -> Result<()> {
        if self.failing.lock().unwrap().contains(write) {
            return Err(anyhow!("{write} refused"));
        }
        Ok(())
    }

    fn unexpected(&self, call: &str) -> ! {
        panic!("unexpected bucket metadata call: {call}")
    }
}

#[async_trait::async_trait]
impl BucketConfigRules for FakeBucketMeta {
    async fn get_lifecycle_config(&self, bucket: &str) -> Result<(Arc<crate::internal::bucket::lifecycle::Lifecycle>, Timestamp)> {
        match self.lifecycle.lock().unwrap().clone() {
            Some((config, at)) => Ok((Arc::new(config), at)),
            None => Err(anyhow!("no lifecycle config for {bucket}")),
        }
    }
    async fn get_notification_config(&self, _bucket: &str) -> Result<Option<Arc<crate::internal::event::Config>>> {
        self.unexpected("get_notification_config")
    }
    async fn get_object_lock_config(&self, _bucket: &str) -> Result<(Arc<crate::internal::bucket::object::lock::Config>, Timestamp)> {
        self.unexpected("get_object_lock_config")
    }
    async fn get_versioning_config(&self, _bucket: &str) -> Result<(Option<Arc<crate::internal::bucket::versioning::Versioning>>, Timestamp)> {
        self.unexpected("get_versioning_config")
    }
    async fn get_quota_config(&self, _ctx: &Ctx, _bucket: &str) -> Result<(Option<Arc<admin_types::BucketQuota>>, Timestamp)> {
        self.unexpected("get_quota_config")
    }
}

#[async_trait::async_trait]
impl BucketConfigDocuments for FakeBucketMeta {
    async fn get_bucket_policy(&self, _bucket: &str) -> Result<(Arc<crate::pkg::policy::BucketPolicy>, Timestamp)> {
        self.unexpected("get_bucket_policy")
    }
    async fn get_tagging_config(&self, _bucket: &str) -> Result<(Arc<crate::s3_client::pkg::tags::Tags>, Timestamp)> {
        self.unexpected("get_tagging_config")
    }
    async fn get_sse_config(&self, _bucket: &str) -> Result<(Arc<crate::internal::bucket::encryption::BucketSSEConfig>, Timestamp)> {
        self.unexpected("get_sse_config")
    }
    async fn get_cors_config_xml(&self, _bucket: &str) -> Result<(Vec<u8>, Timestamp)> {
        self.unexpected("get_cors_config_xml")
    }
    fn get_resident_cors_config(&self, _bucket: &str) -> Result<(Arc<crate::internal::bucket::cors::Config>, Timestamp)> {
        self.unexpected("get_resident_cors_config")
    }
}

#[async_trait::async_trait]
impl BucketReplicationSources for FakeBucketMeta {
    async fn get_replication_config(&self, _ctx: &Ctx, bucket: &str) -> Result<(Arc<crate::internal::bucket::replication::Config>, Timestamp)> {
        match self.replication.lock().unwrap().clone() {
            Some(ReplicationAnswer::Config(config)) => Ok((Arc::new(config), Timestamp::default())),
            Some(ReplicationAnswer::NotConfigured) | None => Err(BucketReplicationConfigNotFound { bucket: bucket.into(), ..Default::default() }.into()),
            Some(ReplicationAnswer::Failing) => Err(anyhow!("replication config of {bucket} unreadable")),
        }
    }
    async fn get_bucket_targets_config(&self, _bucket: &str) -> Result<Arc<admin_types::BucketTargets>> {
        self.unexpected("get_bucket_targets_config")
    }
    async fn get_config_from_disk(&self, _ctx: &Ctx, bucket: &str) -> Result<BucketMetadata> {
        if *self.disk_failing.lock().unwrap() {
            return Err(anyhow!("the record of {bucket} cannot be read"));
        }
        self.metadata.lock().unwrap().get(bucket).cloned().ok_or_else(|| ConfigError::NotFound.into())
    }
    async fn created_at(&self, bucket: &str) -> Result<Timestamp> {
        self.metadata.lock().unwrap().get(bucket).map(|metadata| metadata.created).ok_or_else(|| anyhow!("no metadata of {bucket}"))
    }
}

#[async_trait::async_trait]
impl BucketConfigUpdates for FakeBucketMeta {
    async fn update(&self, _ctx: &Ctx, bucket: &str, config_file: &str, config_data: Vec<u8>) -> Result<Timestamp> {
        self.check("update")?;
        self.writes.lock().unwrap().push(Write::Update { bucket: bucket.into(), file: config_file.into(), data: config_data });
        Ok(Timestamp::now())
    }
    async fn delete(&self, _ctx: &Ctx, bucket: &str, config_file: &str) -> Result<Timestamp> {
        self.check("delete")?;
        self.writes.lock().unwrap().push(Write::Delete { bucket: bucket.into(), file: config_file.into() });
        Ok(Timestamp::now())
    }
    async fn update_and_parse_metadata(&self, _ctx: &Ctx, change: BucketConfigChange<'_>) -> (BucketMetadataUpdate, Option<anyhow::Error>) {
        if let Err(error) = self.check("parsed") {
            return (BucketMetadataUpdate::default(), Some(error));
        }
        self.writes.lock().unwrap().push(Write::Parsed { bucket: change.bucket.into(), file: change.file.into(), data: change.data, at: change.source_time });
        (BucketMetadataUpdate::default(), None)
    }
    async fn update_expiry_lc_config(&self, _ctx: &Ctx, bucket: &str, exp_lc_config: Option<&str>, updated_at: Timestamp) -> Result<()> {
        self.check("expiry")?;
        self.writes.lock().unwrap().push(Write::ExpiryRules { bucket: bucket.into(), rules: exp_lc_config.map(str::to_string), at: updated_at });
        Ok(())
    }
}

#[async_trait::async_trait]
impl BucketMetadataStore for FakeBucketMeta {
    async fn save_metadata(&self, _ctx: &Ctx, obj_api: &Arc<dyn ObjectLayer>, metadata: &mut BucketMetadata) -> Result<()> {
        self.check("save")?;
        if let Some(objects) = obj_api.as_any().downcast_ref::<crate::site_replication::state_workflow_tests::ConfigObjects>() {
            objects.put_bucket_file(metadata);
        }
        self.writes.lock().unwrap().push(Write::Saved { bucket: metadata.name.clone() });
        self.metadata.lock().unwrap().insert(metadata.name.clone(), metadata.clone());
        Ok(())
    }
    fn set(&self, bucket: &str, metadata: BucketMetadata) {
        self.metadata.lock().unwrap().insert(bucket.into(), metadata);
    }
    fn get_value(&self, bucket: &str) -> (BucketMetadata, Result<()>) {
        match self.metadata.lock().unwrap().get(bucket) {
            Some(metadata) => (metadata.clone(), Ok(())),
            None => (BucketMetadata::default(), Err(ConfigError::NotFound.into())),
        }
    }
}

#[async_trait::async_trait]
impl BucketMetadataRegistry for FakeBucketMeta {
    async fn initialize(self: Arc<Self>, _ctx: &Ctx, _buckets: Vec<String>, _obj_api: Option<Arc<dyn ObjectLayer>>) -> Result<()> {
        self.unexpected("initialize")
    }
    fn initialized(&self) -> bool {
        true
    }
    fn remove_entries(&self, _buckets: &[String]) {
        self.unexpected("remove_entries")
    }
    fn count(&self) -> usize {
        self.metadata.lock().unwrap().len()
    }
}

#[async_trait::async_trait]
impl BucketMetadataRefresh for FakeBucketMeta {
    fn reset(&self) {
        self.unexpected("reset")
    }
}
