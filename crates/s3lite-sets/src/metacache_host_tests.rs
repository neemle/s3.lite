use super::*;
use crate::{
    AppState, BatchRotatePools, GetObjectReader, ObjectInfo, ObjectOptions, PoolDecommissionControl, PoolInventory,
    PoolRebalanceControl, PoolRebalanceRunner, PoolStatus, PoolsMaintenance, RebalSaveOpts, StorageInfo,
    TierRemoteOwnership, TierRemoteTuple, locate_in_pools, metacache_of,
};
use anyhow::Result;
use async_trait::async_trait;
use s3lite_ports::cmd::HealingTracker;
use s3lite_bucket_rules::internal::bucket::{cors, encryption, lifecycle, object::lock, replication, versioning};
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::Mutex;
use tokio_util::sync::CancellationToken;

#[derive(Default)]
struct ListingPools {
    deleted_prefixes: Mutex<Vec<(String, String)>>,
    drive_locations: HashMap<String, (i32, i32, i32)>,
}

struct ListingBucketConfig {
    lifecycle: lifecycle::Lifecycle,
    replication: replication::Config,
    targets: crate::admin_types::BucketTargets,
}

s3lite_service_core::impl_hub_any!(ListingBucketConfig);

#[async_trait]
impl crate::BucketConfigDocuments for ListingBucketConfig {
    async fn get_bucket_policy(&self, _: &str) -> Result<(Arc<crate::domain::policy::BucketPolicy>, Timestamp)> { panic!("unexpected policy lookup") }
    async fn get_tagging_config(&self, _: &str) -> Result<(Arc<crate::s3_client::pkg::tags::Tags>, Timestamp)> { panic!("unexpected tags lookup") }
    async fn get_sse_config(&self, _: &str) -> Result<(Arc<encryption::BucketSSEConfig>, Timestamp)> { panic!("unexpected SSE lookup") }
    async fn get_cors_config_xml(&self, _: &str) -> Result<(Vec<u8>, Timestamp)> { panic!("unexpected CORS lookup") }
    fn get_resident_cors_config(&self, _: &str) -> Result<(Arc<cors::Config>, Timestamp)> { panic!("unexpected resident CORS lookup") }
}

#[async_trait]
impl crate::BucketConfigRules for ListingBucketConfig {
    async fn get_lifecycle_config(&self, bucket: &str) -> Result<(Arc<lifecycle::Lifecycle>, Timestamp)> {
        anyhow::ensure!(bucket == "photos", "bucket has no lifecycle configuration");
        Ok((Arc::new(self.lifecycle.clone()), Timestamp::default()))
    }
    async fn get_notification_config(&self, _: &str) -> Result<Option<Arc<crate::internal::event::Config>>> { panic!("unexpected notification lookup") }
    async fn get_object_lock_config(&self, _: &str) -> Result<(Arc<lock::Config>, Timestamp)> { panic!("unexpected raw lock lookup") }
    async fn get_versioning_config(&self, _: &str) -> Result<(Option<Arc<versioning::Versioning>>, Timestamp)> { panic!("unexpected raw versioning lookup") }
    async fn get_quota_config(&self, _: &Ctx, _: &str) -> Result<(Option<Arc<crate::admin_types::BucketQuota>>, Timestamp)> { panic!("unexpected quota lookup") }
}

#[async_trait]
impl crate::BucketReplicationSources for ListingBucketConfig {
    async fn get_replication_config(&self, _: &Ctx, bucket: &str) -> Result<(Arc<replication::Config>, Timestamp)> {
        anyhow::ensure!(bucket == "photos", "bucket has no replication configuration");
        Ok((Arc::new(self.replication.clone()), Timestamp::default()))
    }
    async fn get_bucket_targets_config(&self, _: &str) -> Result<Arc<crate::admin_types::BucketTargets>> { panic!("unexpected target lookup") }
    async fn get_config_from_disk(&self, _: &Ctx, _: &str) -> Result<crate::BucketMetadata> { panic!("unexpected config file read") }
    async fn created_at(&self, _: &str) -> Result<Timestamp> { panic!("unexpected bucket creation lookup") }
}

#[async_trait]
impl crate::BucketConfigUpdates for ListingBucketConfig {
    async fn update(&self, _: &Ctx, _: &str, _: &str, _: Vec<u8>) -> Result<Timestamp> { panic!("unexpected config update") }
    async fn delete(&self, _: &Ctx, _: &str, _: &str) -> Result<Timestamp> { panic!("unexpected config deletion") }
    async fn update_and_parse_metadata(&self, _: &Ctx, _: crate::BucketConfigChange<'_>) -> (crate::BucketMetadataUpdate, Option<anyhow::Error>) { panic!("unexpected metadata update") }
    async fn update_expiry_lc_config(&self, _: &Ctx, _: &str, _: Option<&str>, _: Timestamp) -> Result<()> { panic!("unexpected expiry update") }
}

#[async_trait]
impl crate::BucketMetadataStore for ListingBucketConfig {
    async fn save_metadata(&self, _: &Ctx, _: &Arc<dyn crate::ObjectLayer>, _: &mut crate::BucketMetadata) -> Result<()> { panic!("unexpected metadata save") }
    fn set(&self, _: &str, _: crate::BucketMetadata) { panic!("unexpected metadata set") }
    fn get_value(&self, _: &str) -> (crate::BucketMetadata, Result<()>) { panic!("unexpected whole metadata lookup") }
}

#[async_trait]
impl crate::BucketMetadataRegistry for ListingBucketConfig {
    async fn initialize(self: Arc<Self>, _: &Ctx, _: Vec<String>, _: Option<Arc<dyn crate::ObjectLayer>>) -> Result<()> { panic!("unexpected metadata registry initialization") }
    fn initialized(&self) -> bool { panic!("unexpected metadata registry status") }
    fn remove_entries(&self, _: &[String]) { panic!("unexpected metadata removal") }
    fn count(&self) -> usize { panic!("unexpected metadata count") }
}

impl crate::BucketMetadataRefresh for ListingBucketConfig {
    fn reset(&self) { panic!("unexpected metadata reset") }
}

#[async_trait]
impl crate::BucketVersioningQueries for ListingBucketConfig {
    async fn enabled(&self, _: &str) -> bool { panic!("unexpected versioning projection") }
    async fn prefix_enabled(&self, _: &str, _: &str) -> bool { panic!("unexpected versioned prefix projection") }
    async fn suspended(&self, _: &str) -> bool { panic!("unexpected suspended versioning projection") }
    async fn prefix_suspended(&self, _: &str, _: &str) -> bool { panic!("unexpected suspended prefix projection") }
    async fn get_value(&self, bucket: &str) -> Result<versioning::Versioning> {
        anyhow::ensure!(bucket == "photos", "bucket has no versioning configuration");
        Ok(versioning::Versioning { status: versioning::ENABLED.into(), ..Default::default() })
    }
}

#[async_trait]
impl crate::BucketObjectLockQueries for ListingBucketConfig {
    async fn get_value(&self, bucket: &str) -> Result<lock::Retention> {
        anyhow::ensure!(bucket == "photos", "bucket has no object lock configuration");
        Ok(lock::Retention { lock_enabled: true, ..Default::default() })
    }
}

impl crate::RemoteTargetCatalog for ListingBucketConfig {
    fn list_targets(&self, _: &Ctx, _: &str, _: &str) -> Vec<crate::admin_types::BucketTarget> { panic!("unexpected target list") }
    fn list_bucket_targets(&self, _: &Ctx, bucket: &str) -> Result<crate::admin_types::BucketTargets> {
        anyhow::ensure!(bucket == "photos", "bucket has no remote targets");
        Ok(self.targets.clone())
    }
    fn get_remote_bucket_target_by_arn(&self, _: &Ctx, _: &str, _: &str) -> crate::admin_types::BucketTarget { panic!("unexpected ARN lookup") }
    fn get_remote_target_client(&self, _: &str, _: &str) -> Option<Arc<crate::TargetClient>> { panic!("unexpected target client lookup") }
    fn get_remote_arn(&self, _: &str, _: Option<&crate::admin_types::BucketTarget>, _: &str) -> (String, bool) { panic!("unexpected ARN selection") }
}

#[async_trait]
impl crate::RemoteTargetAdministration for ListingBucketConfig {
    async fn set_target(&self, _: &Ctx, _: &str, _: &crate::admin_types::BucketTarget, _: bool) -> Result<()> { panic!("unexpected target update") }
    async fn remove_target(&self, _: &Ctx, _: &str, _: &str) -> Result<()> { panic!("unexpected target removal") }
    fn update_all_targets(&self, _: &str, _: Option<&crate::admin_types::BucketTargets>) { panic!("unexpected target replacement") }
    fn set(&self, _: &str, _: &crate::BucketMetadata) { panic!("unexpected target metadata update") }
    fn delete(&self, _: &str) { panic!("unexpected target deletion") }
}

impl crate::RemoteTargetHealth for ListingBucketConfig {
    fn is_offline(&self, _: &::url::Url) -> bool { panic!("unexpected network status query") }
    fn mark_offline(&self, _: &::url::Url) { panic!("unexpected network status update") }
    fn health_stats(&self) -> HashMap<String, crate::EpHealth> { panic!("unexpected target health query") }
}

impl crate::SitePeerTargetArns for ListingBucketConfig {
    fn get_remote_arn_for_peer(&self, _: &str, _: &crate::admin_types::PeerInfo) -> String { panic!("unexpected peer ARN lookup") }
}

impl crate::RemoteTargetLocks for ListingBucketConfig {
    fn r_lock(&self) -> parking_lot::RwLockReadGuard<'_, ()> { panic!("unexpected target read lock") }
    fn lock_exclusive(&self) -> parking_lot::RwLockWriteGuard<'_, ()> { panic!("unexpected target write lock") }
}

#[async_trait]
impl crate::RemoteTargetValidation for ListingBucketConfig {
    async fn validate_replication_destination(&self, _: &Ctx, _: &str, _: &replication::Config, _: Option<&crate::ValidateReplicationDestinationOptions>) -> (bool, crate::APIError) {
        panic!("unexpected replication destination validation")
    }
}

s3lite_service_core::impl_hub_any!(ListingPools);

#[async_trait]
impl PoolsMaintenance for ListingPools {
    async fn delete_all(&self, _: &Ctx, bucket: &str, prefix: &str) {
        self.deleted_prefixes.lock().unwrap().push((bucket.to_owned(), prefix.to_owned()));
    }

    async fn delete_bucket_on_peers(&self, _: &str) { panic!("unexpected peer deletion") }
    async fn sweep_purged_markers(&self, _: &Ctx) { panic!("unexpected marker cleanup") }
    async fn load_prefix_usage(&self, _: &CancellationToken, _: &str) -> Result<HashMap<String, u64>> {
        panic!("unexpected prefix usage load")
    }
}

#[async_trait]
impl PoolInventory for ListingPools {
    fn single_pool(&self) -> bool { panic!("unexpected cluster shape query") }
    fn pool_count(&self) -> usize { panic!("unexpected pool count") }
    async fn storage_info(&self, _: &Ctx, _: bool) -> StorageInfo { panic!("unexpected storage query") }
    fn clear_upload_id(&self, _: &str) -> Result<()> { panic!("unexpected upload cleanup") }

    fn locate_drive(&self, id: &str) -> Option<(i32, i32, i32)> {
        self.drive_locations.get(id).copied()
    }
}

impl PoolRebalanceRunner for ListingPools {
    fn start_rebalance(&self) { panic!("unexpected rebalance start") }
}

#[async_trait]
impl PoolRebalanceControl for ListingPools {
    async fn init_rebalance_meta(&self, _: &Ctx, _: &[String]) -> Result<String> { panic!("unexpected rebalance initialization") }
    async fn is_rebalance_started(&self, _: &Ctx) -> bool { panic!("unexpected rebalance query") }
    fn stop_rebalance(&self) -> Result<()> { panic!("unexpected rebalance stop") }
    async fn save_rebalance_stats(&self, _: &Ctx, _: usize, _: RebalSaveOpts) -> Result<()> { panic!("unexpected rebalance save") }
    async fn load_rebalance_meta(&self, _: &Ctx) -> Result<()> { panic!("unexpected rebalance load") }
}

#[async_trait]
impl PoolDecommissionControl for ListingPools {
    async fn decommission(&self, _: &Ctx, _: &[i32]) -> Result<()> { panic!("unexpected decommission start") }
    async fn decommission_cancel(&self, _: &Ctx, _: i32) -> Result<()> { panic!("unexpected decommission cancellation") }
    fn is_decommission_running(&self) -> bool { panic!("unexpected decommission query") }
    async fn status(&self, _: &Ctx, _: i32) -> Result<PoolStatus> { panic!("unexpected pool status query") }
    async fn reload_pool_meta(&self, _: &Ctx) -> Result<()> { panic!("unexpected pool reload") }
}

#[async_trait]
impl TierRemoteOwnership for ListingPools {
    async fn delete_tier_tuple(&self, _: &Ctx, _: &str, _: &str, _: TierRemoteTuple) -> Result<()> { panic!("unexpected tier deletion") }
}

#[async_trait]
impl BatchRotatePools for ListingPools {
    async fn batch_authoritative_version(&self, _: &Ctx, _: &str, _: &str, _: ObjectInfo) -> Result<ObjectInfo> {
        panic!("unexpected batch version lookup")
    }
    async fn batch_authoritative_read(&self, _: &Ctx, _: &str, _: &str, _: ObjectInfo) -> Result<ObjectInfo> {
        panic!("unexpected batch read")
    }
    async fn batch_rotate_read(&self, _: &Ctx, _: &str, _: &str, _: ObjectOptions) -> Result<Option<(ObjectInfo, i64)>> {
        panic!("unexpected rotation read")
    }
    async fn open_pool_source(&self, _: usize, _: &str, _: &str, _: ObjectOptions) -> Result<GetObjectReader> {
        panic!("unexpected pool read")
    }
    fn pool_is_moving(&self, _: usize) -> bool { panic!("unexpected pool movement query") }
    async fn copy_in_pool(&self, _: usize, _: &str, _: &str, _: ObjectInfo, _: ObjectOptions, _: ObjectOptions) -> Result<()> {
        panic!("unexpected in-pool copy")
    }
}

#[tokio::test]
async fn listing_cache_stays_bound_to_its_node_and_routes_prefix_removal_when_pools_are_installed() {
    let app = Box::leak(Box::new(AppState::new()));
    let host = RootMetacacheHost::of(app);
    let ctx = Ctx::background();
    assert!(Arc::ptr_eq(&metacache_of(app), &metacache_of(app)));
    assert_eq!(host.sys_dirs().meta(), app.host_ports().node.sys_dirs().meta());
    assert_eq!(host.debug_log(), *SERVER_DEBUG_LOG);
    assert!(std::ptr::addr_eq(host.decrypter(), &host.decrypter as &dyn s3lite_types::cmd::MetaDecrypter));
    assert!(!host.object_layer_ready());
    assert!(matches!(host.delete_all_support(), DeleteAllSupport::NoObjectLayer));
    app.infra.objects.svc_set(Some(Arc::new(crate::object_layer_tests::ListingObjects(host.sys_dirs()))));
    assert!(host.object_layer_ready());
    assert!(matches!(host.delete_all_support(), DeleteAllSupport::Supported));

    let policy = b"<LifecycleConfiguration><Rule><ID>expire-archive</ID><Status>Enabled</Status><Filter><Prefix>archive/</Prefix></Filter><Expiration><Days>14</Days></Expiration></Rule></LifecycleConfiguration>";
    let target_arn = "arn:s3lite:replication::00000000-0000-4000-8000-000000000001:archive";
    let replication_xml = format!("<ReplicationConfiguration><Rule><ID>copy-archive</ID><Status>Enabled</Status><Priority>1</Priority><Filter><Prefix>archive/</Prefix></Filter><DeleteMarkerReplication><Status>Disabled</Status></DeleteMarkerReplication><Destination><Bucket>{target_arn}</Bucket></Destination></Rule></ReplicationConfiguration>");
    let target = crate::admin_types::BucketTarget { source_bucket: "photos".into(), target_bucket: "archive".into(), endpoint: "archive-2.invalid:9000".into(), arn: target_arn.into(), ..Default::default() };
    let configuration = Arc::new(ListingBucketConfig {
        lifecycle: lifecycle::parse_lifecycle_config(policy.as_slice()).unwrap(),
        replication: replication::parse_config(&mut replication_xml.as_bytes()).unwrap(),
        targets: crate::admin_types::BucketTargets { targets: vec![target.clone()] },
    });
    app.buckets.bucket_metadata_sys.svc_set(Some(configuration.clone()));
    app.buckets.bucket_versioning_sys.svc_set(Some(configuration.clone()));
    app.buckets.bucket_object_lock_sys.svc_set(Some(configuration.clone()));
    app.repl.bucket_target_sys.svc_set(Some(configuration));
    app.ilm.set_lifecycle_sys(Arc::from(crate::new_lifecycle_sys_over(&app.buckets.bucket_metadata_sys, &app.tele, app.host_ports())));
    let meta = host.bucket_listing_meta(&ctx, "photos").await;
    assert!(meta.lifecycle.unwrap().has_active_rules("archive/"));
    assert!(meta.versioning.unwrap().enabled());
    assert!(meta.retention.lock_enabled);
    assert_eq!(meta.replication.config.unwrap().rules[0].id, "copy-archive");
    assert_eq!(meta.replication.remotes.unwrap().targets, [target]);
    assert!(host.bucket_versioning("photos").await.unwrap().enabled());
    let unconfigured = host.bucket_listing_meta(&ctx, "scratch").await;
    assert!(unconfigured.lifecycle.is_none() && unconfigured.versioning.is_none());
    assert!(!unconfigured.retention.lock_enabled);
    let options = ListPathOptions { bucket: "photos".into(), ..Default::default() };
    let mut prefix = MetaCacheEntry { name: "archive/".into(), ..Default::default() };
    assert!(!host.trigger_expiry_and_repl(&ctx, &options, &mut prefix));

    host.delete_all(&ctx, "photos", "without-pools/").await;
    let pools = Arc::new(ListingPools::default());
    app.infra.pools.svc_set(Some(pools.clone()));
    host.delete_all(&ctx, "photos", "archive/").await;
    assert_eq!(*pools.deleted_prefixes.lock().unwrap(), [("photos".into(), "archive/".into())]);
}

#[test]
fn healing_tracker_reloads_a_drives_position_or_marks_it_unknown_after_pool_reconfiguration() {
    let app = Box::leak(Box::new(AppState::new()));
    let drive_id = uuid::Uuid::new_v4().to_string();
    let mut tracker = HealingTracker { id: drive_id.clone(), pool_index: 0, set_index: 1, disk_index: 2, ..Default::default() };
    locate_in_pools(&mut tracker, &app.infra);
    assert_eq!((tracker.pool_index, tracker.set_index, tracker.disk_index), (0, 1, 2));

    let pools = ListingPools { drive_locations: HashMap::from([(drive_id, (2, 1, 3))]), ..Default::default() };
    app.infra.pools.svc_set(Some(Arc::new(pools)));
    locate_in_pools(&mut tracker, &app.infra);
    assert_eq!((tracker.pool_index, tracker.set_index, tracker.disk_index), (2, 1, 3));
    app.infra.pools.svc_set(Some(Arc::new(ListingPools::default())));
    locate_in_pools(&mut tracker, &app.infra);
    assert_eq!((tracker.pool_index, tracker.set_index, tracker.disk_index), (-1, -1, -1));
}
