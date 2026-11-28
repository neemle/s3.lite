use crate::{
    AppState, BucketConfigChange, BucketConfigDocuments, BucketConfigRules, BucketConfigUpdates, BucketMetadata,
    BucketMetadataRefresh, BucketMetadataRegistry, BucketMetadataStore, BucketMetadataUpdate, BucketReplicationSources,
    EpHealth, RemoteTargetAdministration, RemoteTargetCatalog, RemoteTargetHealth, RemoteTargetLocks,
    RemoteTargetValidation, SitePeerTargetArns, TargetClient, ValidateReplicationDestinationOptions, admin_types,
    internal::{
        bucket::{cors, encryption as bucketsse, lifecycle, object::lock as objectlock, replication, versioning},
        event,
    },
    pkg::policy,
};
use anyhow::{Error, Result};
use parking_lot::RwLock;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_service_core::s3_client::pkg::tags;
use s3lite_time::Timestamp;
use s3lite_types::reloc::api_errors::APIError;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

pub(super) struct BucketCaches {
    pub(super) metadata: RwLock<HashSet<String>>,
    pub(super) targets: RwLock<HashSet<String>>,
}

impl BucketCaches {
    pub(super) fn install(app: &AppState) -> Arc<Self> {
        let buckets = HashSet::from(["photos".into(), "videos".into()]);
        let caches = Arc::new(Self {
            metadata: RwLock::new(buckets.clone()),
            targets: RwLock::new(buckets),
        });
        app.buckets.bucket_metadata_sys.svc_set(Some(caches.clone()));
        app.repl.bucket_target_sys.svc_set(Some(caches.clone()));
        caches
    }
}

s3lite_service_core::impl_hub_any!(BucketCaches);

#[async_trait::async_trait]
impl BucketConfigDocuments for BucketCaches {
    async fn get_bucket_policy(&self, _bucket: &str) -> Result<(Arc<policy::BucketPolicy>, Timestamp)> {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }

    async fn get_tagging_config(&self, _bucket: &str) -> Result<(Arc<tags::Tags>, Timestamp)> {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }

    async fn get_sse_config(&self, _bucket: &str) -> Result<(Arc<bucketsse::BucketSSEConfig>, Timestamp)> {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }

    async fn get_cors_config_xml(&self, _bucket: &str) -> Result<(Vec<u8>, Timestamp)> {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }

    fn get_resident_cors_config(&self, _bucket: &str) -> Result<(Arc<cors::Config>, Timestamp)> {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }
}

#[async_trait::async_trait]
impl BucketConfigRules for BucketCaches {
    async fn get_lifecycle_config(&self, _bucket: &str) -> Result<(Arc<lifecycle::Lifecycle>, Timestamp)> {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }

    async fn get_notification_config(&self, _bucket: &str) -> Result<Option<Arc<event::Config>>> {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }

    async fn get_object_lock_config(&self, _bucket: &str) -> Result<(Arc<objectlock::Config>, Timestamp)> {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }

    async fn get_versioning_config(&self, _bucket: &str) -> Result<(Option<Arc<versioning::Versioning>>, Timestamp)> {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }

    async fn get_quota_config(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
    ) -> Result<(Option<Arc<admin_types::BucketQuota>>, Timestamp)> {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }
}

#[async_trait::async_trait]
impl BucketReplicationSources for BucketCaches {
    async fn get_replication_config(&self, _ctx: &Ctx, _bucket: &str) -> Result<(Arc<replication::Config>, Timestamp)> {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }

    async fn get_bucket_targets_config(&self, _bucket: &str) -> Result<Arc<admin_types::BucketTargets>> {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }

    async fn get_config_from_disk(&self, _ctx: &Ctx, _bucket: &str) -> Result<BucketMetadata> {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }

    async fn created_at(&self, _bucket: &str) -> Result<Timestamp> {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }
}

#[async_trait::async_trait]
impl BucketConfigUpdates for BucketCaches {
    async fn update(&self, _ctx: &Ctx, _bucket: &str, _config_file: &str, _config_data: Vec<u8>) -> Result<Timestamp> {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }

    async fn delete(&self, _ctx: &Ctx, _bucket: &str, _config_file: &str) -> Result<Timestamp> {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }

    async fn update_and_parse_metadata(
        &self,
        _ctx: &Ctx,
        _change: BucketConfigChange<'_>,
    ) -> (BucketMetadataUpdate, Option<Error>) {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }

    async fn update_expiry_lc_config(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _exp_lc_config: Option<&str>,
        _updated_at: Timestamp,
    ) -> Result<()> {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }
}

#[async_trait::async_trait]
impl BucketMetadataStore for BucketCaches {
    async fn save_metadata(
        &self,
        _ctx: &Ctx,
        _obj_api: &Arc<dyn ObjectLayer>,
        _metadata: &mut BucketMetadata,
    ) -> Result<()> {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }

    fn set(&self, _bucket: &str, _metadata: BucketMetadata) {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }

    fn get_value(&self, _bucket: &str) -> (BucketMetadata, Result<()>) {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }
}

#[async_trait::async_trait]
impl BucketMetadataRegistry for BucketCaches {
    async fn initialize(
        self: Arc<Self>,
        _ctx: &Ctx,
        _buckets: Vec<String>,
        _obj_api: Option<Arc<dyn ObjectLayer>>,
    ) -> Result<()> {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }

    fn initialized(&self) -> bool {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }

    fn remove_entries(&self, buckets: &[String]) {
        let mut metadata = self.metadata.write();
        for bucket in buckets {
            metadata.remove(bucket);
        }
    }

    fn count(&self) -> usize {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }
}

impl BucketMetadataRefresh for BucketCaches {
    fn reset(&self) {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }
}

impl RemoteTargetCatalog for BucketCaches {
    fn list_targets(&self, _ctx: &Ctx, _bucket: &str, _arn_type: &str) -> Vec<admin_types::BucketTarget> {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }

    fn list_bucket_targets(&self, _ctx: &Ctx, _bucket: &str) -> Result<admin_types::BucketTargets> {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }

    fn get_remote_bucket_target_by_arn(&self, _ctx: &Ctx, _bucket: &str, _arn: &str) -> admin_types::BucketTarget {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }

    fn get_remote_target_client(&self, _bucket: &str, _arn: &str) -> Option<Arc<TargetClient>> {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }

    fn get_remote_arn(
        &self,
        _bucket: &str,
        _target: Option<&admin_types::BucketTarget>,
        _depl_id: &str,
    ) -> (String, bool) {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }
}

#[async_trait::async_trait]
impl RemoteTargetAdministration for BucketCaches {
    async fn set_target(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _target: &admin_types::BucketTarget,
        _update: bool,
    ) -> Result<()> {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }

    async fn remove_target(&self, _ctx: &Ctx, _bucket: &str, _arn_str: &str) -> Result<()> {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }

    fn update_all_targets(&self, _bucket: &str, _tgts: Option<&admin_types::BucketTargets>) {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }

    fn set(&self, _bucket: &str, _metadata: &BucketMetadata) {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }

    fn delete(&self, bucket: &str) {
        self.targets.write().remove(bucket);
    }
}

impl RemoteTargetHealth for BucketCaches {
    fn is_offline(&self, _endpoint: &url::Url) -> bool {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }

    fn mark_offline(&self, _endpoint: &url::Url) {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }

    fn health_stats(&self) -> HashMap<String, EpHealth> {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }
}

impl SitePeerTargetArns for BucketCaches {
    fn get_remote_arn_for_peer(&self, _bucket: &str, _peer: &admin_types::PeerInfo) -> String {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }
}

#[async_trait::async_trait]
impl RemoteTargetValidation for BucketCaches {
    async fn validate_replication_destination(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _r_cfg: &crate::internal::bucket::replication::Config,
        _options: Option<&ValidateReplicationDestinationOptions>,
    ) -> (bool, APIError) {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }
}

impl RemoteTargetLocks for BucketCaches {
    fn r_lock(&self) -> parking_lot::RwLockReadGuard<'_, ()> {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }

    fn lock_exclusive(&self) -> parking_lot::RwLockWriteGuard<'_, ()> {
        panic!("a bucket deletion broadcast only invalidates local cached entries")
    }
}
