use super::*;
use s3lite_bucket_rules::internal::{bucket::{cors, encryption as bucketsse}, event};
use s3lite_bucket_types::{
    BucketConfigChange, BucketConfigDocuments, BucketConfigRules, BucketConfigUpdates, BucketMetadataRefresh,
    BucketMetadataRegistry, BucketMetadataStore, BucketMetadataUpdate, BucketReplicationSources,
};
use s3lite_policy::domain::policy;

enum StoredReplicationConfig {
    Config(replication::Config),
    Absent,
    Unreadable,
}

crate::impl_hub_any!(StoredReplicationConfig);

#[async_trait::async_trait]
impl BucketConfigDocuments for StoredReplicationConfig {
    async fn get_bucket_policy(&self, _: &str) -> Result<(Arc<policy::BucketPolicy>, Timestamp)> { unreachable!() }
    async fn get_tagging_config(&self, _: &str) -> Result<(Arc<tags::Tags>, Timestamp)> { unreachable!() }
    async fn get_sse_config(&self, _: &str) -> Result<(Arc<bucketsse::BucketSSEConfig>, Timestamp)> { unreachable!() }
    async fn get_cors_config_xml(&self, _: &str) -> Result<(Vec<u8>, Timestamp)> { unreachable!() }
    fn get_resident_cors_config(&self, _: &str) -> Result<(Arc<cors::Config>, Timestamp)> { unreachable!() }
}

#[async_trait::async_trait]
impl BucketConfigRules for StoredReplicationConfig {
    async fn get_lifecycle_config(&self, _: &str) -> Result<(Arc<lifecycle::Lifecycle>, Timestamp)> { unreachable!() }
    async fn get_notification_config(&self, _: &str) -> Result<Option<Arc<event::Config>>> { unreachable!() }
    async fn get_object_lock_config(&self, _: &str) -> Result<(Arc<objectlock::Config>, Timestamp)> { unreachable!() }
    async fn get_versioning_config(&self, _: &str) -> Result<(Option<Arc<versioning::Versioning>>, Timestamp)> { unreachable!() }
    async fn get_quota_config(&self, _: &Ctx, _: &str) -> Result<(Option<Arc<admin_types::BucketQuota>>, Timestamp)> { unreachable!() }
}

#[async_trait::async_trait]
impl BucketConfigUpdates for StoredReplicationConfig {
    async fn update(&self, _: &Ctx, _: &str, _: &str, _: Vec<u8>) -> Result<Timestamp> { unreachable!() }
    async fn delete(&self, _: &Ctx, _: &str, _: &str) -> Result<Timestamp> { unreachable!() }
    async fn update_and_parse_metadata(&self, _: &Ctx, _: BucketConfigChange<'_>) -> (BucketMetadataUpdate, Option<Error>) { unreachable!() }
    async fn update_expiry_lc_config(&self, _: &Ctx, _: &str, _: Option<&str>, _: Timestamp) -> Result<()> { unreachable!() }
}

#[async_trait::async_trait]
impl BucketMetadataStore for StoredReplicationConfig {
    async fn save_metadata(&self, _: &Ctx, _: &Arc<dyn ObjectLayer>, _: &mut BucketMetadata) -> Result<()> { unreachable!() }
    fn set(&self, _: &str, _: BucketMetadata) { unreachable!() }
    fn get_value(&self, _: &str) -> (BucketMetadata, Result<()>) { unreachable!() }
}

#[async_trait::async_trait]
impl BucketMetadataRegistry for StoredReplicationConfig {
    async fn initialize(self: Arc<Self>, _: &Ctx, _: Vec<String>, _: Option<Arc<dyn ObjectLayer>>) -> Result<()> { unreachable!() }
    fn initialized(&self) -> bool { true }
    fn remove_entries(&self, _: &[String]) { unreachable!() }
    fn count(&self) -> usize { unreachable!() }
}

impl BucketMetadataRefresh for StoredReplicationConfig {
    fn reset(&self) { unreachable!() }
}

#[async_trait::async_trait]
impl BucketReplicationSources for StoredReplicationConfig {
    async fn get_replication_config(&self, _: &Ctx, bucket: &str) -> Result<(Arc<replication::Config>, Timestamp)> {
        assert_eq!(bucket, "records");
        match self {
            Self::Config(config) => Ok((Arc::new(config.clone()), Timestamp::default())),
            Self::Absent => Err(BucketReplicationConfigNotFound {
                bucket: bucket.to_owned(),
                ..Default::default()
            }
            .into()),
            Self::Unreadable => Err(StorageError::FileCorrupt.into()),
        }
    }

    async fn get_bucket_targets_config(&self, _: &str) -> Result<Arc<admin_types::BucketTargets>> {
        unreachable!("reading replication configuration does not read the targets")
    }

    async fn get_config_from_disk(&self, _: &Ctx, _: &str) -> Result<BucketMetadata> {
        unreachable!("this request reads the resident replication configuration")
    }

    async fn created_at(&self, _: &str) -> Result<Timestamp> {
        unreachable!("reading replication configuration does not read creation time")
    }
}

#[tokio::test]
async fn replication_config_lookup_distinguishes_a_missing_rule_set_from_an_unreadable_one() {
    let mut xml = b"<ReplicationConfiguration><Rule><ID>backup</ID><Status>Enabled</Status><Priority>1</Priority><Destination><Bucket>arn:aws:s3:::archive</Bucket></Destination></Rule></ReplicationConfiguration>".as_slice();
    let config = replication::parse_config(&mut xml).unwrap();
    let configured = StoredReplicationConfig::Config(config.clone());
    let ctx = Ctx::background();
    assert_eq!(
        read_replication_config(&configured, &ctx, "records").await.unwrap(),
        Some(config)
    );
    assert!(
        read_replication_config(&StoredReplicationConfig::Absent, &ctx, "records")
            .await
            .unwrap()
            .is_none()
    );
    let error = read_replication_config(&StoredReplicationConfig::Unreadable, &ctx, "records")
        .await
        .unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FileCorrupt));
}

#[tokio::test]
async fn replication_reads_the_current_bucket_rules_from_the_metadata_service() {
    let buckets = BucketsState::new();
    let ctx = Ctx::background();
    let xml = b"<ReplicationConfiguration><Rule><ID>archive-reports</ID><Status>Enabled</Status><Priority>1</Priority><Destination><Bucket>arn:aws:s3:::archive</Bucket></Destination></Rule></ReplicationConfiguration>";
    let config = replication::parse_config(&mut xml.as_slice()).unwrap();
    buckets.bucket_metadata_sys.svc_set(Some(Arc::new(StoredReplicationConfig::Config(config.clone()))));
    assert_eq!(get_replication_config(&buckets, &ctx, "records").await.unwrap(), Some(config));

    buckets.bucket_metadata_sys.svc_set(Some(Arc::new(StoredReplicationConfig::Absent)));
    assert!(get_replication_config(&buckets, &ctx, "records").await.unwrap().is_none());
}

struct NodeReplicationStats;
crate::impl_hub_any!(NodeReplicationStats);

#[async_trait::async_trait]
impl ReplicationStatsReports for NodeReplicationStats {
    fn get_all(&self) -> HashMap<String, BucketReplicationStats> { unreachable!() }
    fn get_value(&self, _: &str) -> BucketReplicationStats { unreachable!() }
    async fn get_all_latest(&self, _: &HashMap<String, BucketUsageInfo>) -> Option<HashMap<String, BucketStats>> { unreachable!() }
    async fn get_latest_replication_stats(&self, _: &str) -> BucketStats { unreachable!() }
    fn get_sr_metrics_for_node(&self) -> SRMetricsSummary {
        SRMetricsSummary { replica_count: 2, replica_size: 1024, ..Default::default() }
    }
}

impl ReplicationNodeQueueStats for NodeReplicationStats {
    fn get_node_queue_stats(&self, _: &str) -> ReplQNodeStats { unreachable!() }
    fn get_node_queue_stats_summary(&self) -> ReplQNodeStats { unreachable!() }
    fn get_proxy_stats(&self, _: &str) -> ProxyMetric { unreachable!() }
    fn inc_proxy(&self, _: &str, _: ReplProxyAPI, _: bool) { unreachable!() }
}

#[async_trait::async_trait]
impl ReplicationStatsUpdates for NodeReplicationStats {
    async fn update(&self, _: &str, _: &ReplicatedTargetInfo, _: replication::StatusType, _: replication::StatusType) { unreachable!() }
    fn update_replica_stat(&self, _: &str, _: i64) { unreachable!() }
    fn delete(&self, _: &str) { unreachable!() }
    async fn track_ewma(&self) { unreachable!() }
    fn update_moving_avg(&self) { unreachable!() }
}

#[test]
fn replication_reports_use_the_statistics_service_installed_for_this_node() {
    let replication = ReplState::new();
    let installed: Arc<dyn ReplicationStatsHandle> = Arc::new(NodeReplicationStats);
    replication.replication_stats.svc_set(Some(installed.clone()));
    let active = current_replication_stats(&replication);
    assert!(Arc::ptr_eq(&active, &installed));
    let summary = active.get_sr_metrics_for_node();
    assert_eq!((summary.replica_count, summary.replica_size), (2, 1024));
}

#[tokio::test(start_paused = true)]
async fn retries_wait_no_more_than_one_second_between_attempts() {
    let started = tokio::time::Instant::now();
    retry_pause().await;
    assert!(started.elapsed() <= Duration::from_secs(1));
}
