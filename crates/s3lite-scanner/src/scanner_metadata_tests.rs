use crate::cmd::*;
use anyhow::{Error, Result, anyhow};
use async_trait::async_trait;
use s3lite_bucket_rules::internal::bucket::{cors, encryption, lifecycle, object::lock, replication, versioning};
use s3lite_ctx::Ctx;
use s3lite_policy::domain::policy;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_s3client::pkg::tags;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Default)]
pub(crate) struct ScannerMetadata {
    pub(crate) lifecycle: Option<lifecycle::Lifecycle>,
    pub(crate) replication: Option<replication::Config>,
}

s3lite_service_core::impl_hub_any!(ScannerMetadata);

#[async_trait]
impl BucketConfigRules for ScannerMetadata {
    async fn get_lifecycle_config(&self, _: &str) -> Result<(Arc<lifecycle::Lifecycle>, Timestamp)> {
        self.lifecycle.clone().map(|config| (Arc::new(config), Timestamp::default()))
            .ok_or_else(|| anyhow!("lifecycle configuration unavailable"))
    }

    async fn get_notification_config(&self, _: &str) -> Result<Option<Arc<internal::event::Config>>> {
        Ok(None)
    }

    async fn get_object_lock_config(&self, _: &str) -> Result<(Arc<lock::Config>, Timestamp)> { unreachable!() }
    async fn get_versioning_config(&self, _: &str) -> Result<(Option<Arc<versioning::Versioning>>, Timestamp)> {
        unreachable!()
    }

    async fn get_quota_config(&self, _: &Ctx, _: &str) -> Result<(Option<Arc<admin_types::BucketQuota>>, Timestamp)> {
        unreachable!()
    }
}

#[async_trait]
impl BucketReplicationSources for ScannerMetadata {
    async fn get_replication_config(&self, _: &Ctx, _: &str) -> Result<(Arc<replication::Config>, Timestamp)> {
        self.replication.clone().map(|config| (Arc::new(config), Timestamp::default()))
            .ok_or_else(|| anyhow!("replication configuration unavailable"))
    }

    async fn get_bucket_targets_config(&self, _: &str) -> Result<Arc<admin_types::BucketTargets>> { unreachable!() }
    async fn get_config_from_disk(&self, _: &Ctx, _: &str) -> Result<BucketMetadata> { unreachable!() }
    async fn created_at(&self, _: &str) -> Result<Timestamp> { unreachable!() }
}

#[async_trait]
impl BucketConfigDocuments for ScannerMetadata {
    async fn get_bucket_policy(&self, _: &str) -> Result<(Arc<policy::BucketPolicy>, Timestamp)> { unreachable!() }
    async fn get_tagging_config(&self, _: &str) -> Result<(Arc<tags::Tags>, Timestamp)> { unreachable!() }
    async fn get_sse_config(&self, _: &str) -> Result<(Arc<encryption::BucketSSEConfig>, Timestamp)> { unreachable!() }
    async fn get_cors_config_xml(&self, _: &str) -> Result<(Vec<u8>, Timestamp)> { unreachable!() }
    fn get_resident_cors_config(&self, _: &str) -> Result<(Arc<cors::Config>, Timestamp)> { unreachable!() }
}

#[async_trait]
impl BucketConfigUpdates for ScannerMetadata {
    async fn update(&self, _: &Ctx, _: &str, _: &str, _: Vec<u8>) -> Result<Timestamp> { unreachable!() }
    async fn delete(&self, _: &Ctx, _: &str, _: &str) -> Result<Timestamp> { unreachable!() }
    async fn update_and_parse_metadata(&self, _: &Ctx, _: BucketConfigChange<'_>)
        -> (BucketMetadataUpdate, Option<Error>) {
        unreachable!()
    }

    async fn update_expiry_lc_config(&self, _: &Ctx, _: &str, _: Option<&str>, _: Timestamp) -> Result<()> {
        unreachable!()
    }
}

#[async_trait]
impl BucketMetadataStore for ScannerMetadata {
    async fn save_metadata(&self, _: &Ctx, _: &Arc<dyn ObjectLayer>, _: &mut BucketMetadata) -> Result<()> {
        unreachable!()
    }

    fn set(&self, _: &str, _: BucketMetadata) { unreachable!() }
    fn get_value(&self, _: &str) -> (BucketMetadata, Result<()>) { unreachable!() }
}

#[async_trait]
impl BucketMetadataRegistry for ScannerMetadata {
    async fn initialize(self: Arc<Self>, _: &Ctx, _: Vec<String>, _: Option<Arc<dyn ObjectLayer>>) -> Result<()> {
        unreachable!()
    }

    fn initialized(&self) -> bool { true }
    fn remove_entries(&self, _: &[String]) { unreachable!() }
    fn count(&self) -> usize { unreachable!() }
}

impl BucketMetadataRefresh for ScannerMetadata {
    fn reset(&self) { unreachable!() }
}

pub(crate) struct ScannerTiers(pub(crate) Vec<admin_types::TierConfig>);

s3lite_service_core::impl_hub_any!(ScannerTiers);

#[async_trait]
impl TierLookup for ScannerTiers {
    fn empty(&self) -> bool { self.0.is_empty() }
    fn tier_type(&self, _: &str) -> String { unreachable!() }
    fn list_tiers(&self) -> Vec<admin_types::TierConfig> { self.0.clone() }
    fn is_tier_valid(&self, name: &str) -> bool { self.0.iter().any(|tier| tier.name == name) }
    async fn get_driver(&self, _: &Ctx, _: &str) -> Result<Arc<dyn WarmBackend>> { unreachable!() }
}

#[async_trait]
impl TierConfigEditing for ScannerTiers {
    async fn add_entry(&self, _: &Ctx, _: admin_types::TierConfig, _: bool) -> Result<()> { unreachable!() }
    async fn edit(&self, _: &Ctx, _: &str, _: admin_types::TierCreds) -> Result<()> { unreachable!() }
    async fn remove_entries(&self, _: &Ctx, _: &str, _: bool) -> Result<()> { unreachable!() }
    async fn verify(&self, _: &Ctx, _: &str) -> Result<()> { unreachable!() }
    async fn save(&self, _: &Ctx, _: &dyn ObjectLayer) -> Result<()> { unreachable!() }
}

#[async_trait]
impl TierConfigReloading for ScannerTiers {
    async fn reload(&self, _: &Ctx, _: &dyn ObjectLayer) -> Result<()> { unreachable!() }
    fn refreshed_at(&self) -> Timestamp { unreachable!() }
    async fn initialize(self: Arc<Self>, _: &Ctx, _: Arc<dyn ObjectLayer>) -> Result<()> { unreachable!() }
}

#[derive(Default)]
pub(crate) struct ScannerTargets {
    pub(crate) targets: admin_types::BucketTargets,
    pub(crate) unavailable: bool,
    lock: parking_lot::RwLock<()>,
}

s3lite_service_core::impl_hub_any!(ScannerTargets);

impl ScannerTargets {
    pub(crate) fn with_targets(targets: Vec<admin_types::BucketTarget>) -> Self {
        Self { targets: admin_types::BucketTargets { targets }, ..Default::default() }
    }
}

impl RemoteTargetCatalog for ScannerTargets {
    fn list_targets(&self, _: &Ctx, _: &str, _: &str) -> Vec<admin_types::BucketTarget> { unreachable!() }
    fn list_bucket_targets(&self, _: &Ctx, _: &str) -> Result<admin_types::BucketTargets> {
        if self.unavailable {
            return Err(anyhow!("target registry unavailable"));
        }
        Ok(self.targets.clone())
    }

    fn get_remote_bucket_target_by_arn(&self, _: &Ctx, _: &str, _: &str) -> admin_types::BucketTarget {
        unreachable!()
    }

    fn get_remote_target_client(&self, _: &str, _: &str) -> Option<Arc<TargetClient>> { unreachable!() }
    fn get_remote_arn(&self, _: &str, _: Option<&admin_types::BucketTarget>, _: &str) -> (String, bool) {
        unreachable!()
    }
}

#[async_trait]
impl RemoteTargetAdministration for ScannerTargets {
    async fn set_target(&self, _: &Ctx, _: &str, _: &admin_types::BucketTarget, _: bool) -> Result<()> {
        unreachable!()
    }
    async fn remove_target(&self, _: &Ctx, _: &str, _: &str) -> Result<()> { unreachable!() }
    fn update_all_targets(&self, _: &str, _: Option<&admin_types::BucketTargets>) { unreachable!() }
    fn set(&self, _: &str, _: &BucketMetadata) { unreachable!() }
    fn delete(&self, _: &str) { unreachable!() }
}

impl RemoteTargetHealth for ScannerTargets {
    fn is_offline(&self, _: &url::Url) -> bool { unreachable!() }
    fn mark_offline(&self, _: &url::Url) { unreachable!() }
    fn health_stats(&self) -> HashMap<String, EpHealth> { unreachable!() }
}

impl SitePeerTargetArns for ScannerTargets {
    fn get_remote_arn_for_peer(&self, _: &str, _: &admin_types::PeerInfo) -> String { unreachable!() }
}

#[async_trait]
impl RemoteTargetValidation for ScannerTargets {
    async fn validate_replication_destination(&self, _: &Ctx, _: &str, _: &replication::Config,
        _: Option<&ValidateReplicationDestinationOptions>) -> (bool, APIError) {
        unreachable!()
    }
}

impl RemoteTargetLocks for ScannerTargets {
    fn r_lock(&self) -> parking_lot::RwLockReadGuard<'_, ()> { self.lock.read() }
    fn lock_exclusive(&self) -> parking_lot::RwLockWriteGuard<'_, ()> { self.lock.write() }
}
