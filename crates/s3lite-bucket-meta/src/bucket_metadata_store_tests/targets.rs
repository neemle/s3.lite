use crate::internal::{bucket::replication, event};
use crate::{
    APIError, EpHealth, EventArgs, HubAny, NotificationRules, NotificationTargets, RemoteTargetAdministration,
    RemoteTargetCatalog, RemoteTargetHealth, RemoteTargetLocks, RemoteTargetValidation, SitePeerTargetArns,
    TargetClient, ValidateReplicationDestinationOptions,
};
use crate::{BucketMetadata, BucketMetadataSys};
use anyhow::Result;
use async_trait::async_trait;
use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub(super) struct MetadataTargets {
    pub(super) notifications: Mutex<Vec<Timestamp>>,
    pub(super) replications: Mutex<Vec<Timestamp>>,
}

impl HubAny for MetadataTargets {
    fn hub_as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn hub_into_any_arc(self: Arc<Self>) -> Arc<dyn std::any::Any + Send + Sync> {
        self
    }
}

impl NotificationRules for MetadataTargets {
    fn set(&self, bucket: &str, metadata: &BucketMetadata) {
        assert_eq!(bucket, metadata.name);
        self.notifications.lock().unwrap().push(metadata.last_update());
    }

    fn add_rules_map(&self, _: &str, _: event::RulesMap) {
        panic!("unexpected rule-map update");
    }
    fn remove_notification(&self, _: &str) {
        panic!("unexpected notification removal");
    }
    fn remove_all_bucket_targets(&self) {
        panic!("unexpected bucket target removal");
    }
    fn deliver_entry(&self, _: EventArgs) {
        panic!("unexpected event delivery");
    }
}

impl NotificationTargets for MetadataTargets {
    fn target_list(&self) -> Arc<event::TargetList> {
        panic!("unexpected target list");
    }
    fn targets(&self) -> Vec<Arc<dyn event::Target>> {
        panic!("unexpected target lookup");
    }
    fn get_arn_list(&self) -> Vec<String> {
        panic!("unexpected ARN lookup");
    }
    fn init_bucket_targets(&self) -> Result<()> {
        panic!("unexpected target setup");
    }
}

#[async_trait]
impl RemoteTargetAdministration for MetadataTargets {
    fn set(&self, bucket: &str, metadata: &BucketMetadata) {
        assert_eq!(bucket, metadata.name);
        self.replications.lock().unwrap().push(metadata.last_update());
    }

    async fn set_target(&self, _: &Ctx, _: &str, _: &admin_types::BucketTarget, _: bool) -> Result<()> {
        panic!("unexpected single target write");
    }
    async fn remove_target(&self, _: &Ctx, _: &str, _: &str) -> Result<()> {
        panic!("unexpected single target removal");
    }
    fn update_all_targets(&self, _: &str, _: Option<&admin_types::BucketTargets>) {
        panic!("unexpected target replacement");
    }
    fn delete(&self, _: &str) {
        panic!("unexpected target registry deletion");
    }
}

impl RemoteTargetCatalog for MetadataTargets {
    fn list_targets(&self, _: &Ctx, _: &str, _: &str) -> Vec<admin_types::BucketTarget> {
        panic!("unexpected target listing");
    }
    fn list_bucket_targets(&self, _: &Ctx, _: &str) -> Result<admin_types::BucketTargets> {
        panic!("unexpected bucket target listing");
    }
    fn get_remote_bucket_target_by_arn(&self, _: &Ctx, _: &str, _: &str) -> admin_types::BucketTarget {
        panic!("unexpected target lookup");
    }
    fn get_remote_target_client(&self, _: &str, _: &str) -> Option<Arc<TargetClient>> {
        panic!("unexpected client lookup");
    }
    fn get_remote_arn(&self, _: &str, _: Option<&admin_types::BucketTarget>, _: &str) -> (String, bool) {
        panic!("unexpected remote ARN lookup");
    }
}

impl RemoteTargetHealth for MetadataTargets {
    fn is_offline(&self, _: &url::Url) -> bool {
        panic!("unexpected health query");
    }
    fn mark_offline(&self, _: &url::Url) {
        panic!("unexpected health update");
    }
    fn health_stats(&self) -> HashMap<String, EpHealth> {
        panic!("unexpected health stats");
    }
}

impl SitePeerTargetArns for MetadataTargets {
    fn get_remote_arn_for_peer(&self, _: &str, _: &admin_types::PeerInfo) -> String {
        panic!("unexpected peer ARN lookup");
    }
}

impl RemoteTargetLocks for MetadataTargets {
    fn r_lock(&self) -> parking_lot::RwLockReadGuard<'_, ()> {
        panic!("unexpected target read lock");
    }
    fn lock_exclusive(&self) -> parking_lot::RwLockWriteGuard<'_, ()> {
        panic!("unexpected target write lock");
    }
}

#[async_trait]
impl RemoteTargetValidation for MetadataTargets {
    async fn validate_replication_destination(
        &self,
        _: &Ctx,
        _: &str,
        _: &replication::Config,
        _: Option<&ValidateReplicationDestinationOptions>,
    ) -> (bool, APIError) {
        panic!("unexpected remote validation");
    }
}

pub(super) fn install(sys: &BucketMetadataSys) -> Arc<MetadataTargets> {
    let targets = Arc::new(MetadataTargets::default());
    sys.notify.event_notifier.svc_set(Some(targets.clone()));
    sys.repl.bucket_target_sys.svc_set(Some(targets.clone()));
    targets
}
