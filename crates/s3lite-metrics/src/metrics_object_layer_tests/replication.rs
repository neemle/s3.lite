use super::{app_with_storage, bucket_usage::PHOTOS_SCAN};
use crate::{
    APIError, AppState, BucketMetadata, EpHealth, MetricsGroupOpts, RemoteTargetAdministration, RemoteTargetCatalog,
    RemoteTargetHealth, RemoteTargetLocks, RemoteTargetValidation, ReplProxyAPI, ReplicatedTargetInfo,
    ReplicationNodeQueueStats, ReplicationStatsReports, ReplicationStatsUpdates, SRMetricsSummary, SitePeerTargetArns,
    TargetClient, ValidateReplicationDestinationOptions, get_replication_node_metrics, get_replication_site_metrics,
    new_metric_groups,
};
use anyhow::Result;
use s3lite_admin_types::{BucketTarget, BucketTargets, PeerInfo, ProxyMetric};
use s3lite_ctx::Ctx;
use s3lite_types::cmd::{BucketReplicationStat, BucketReplicationStats, BucketStats, BucketUsageInfo, ReplQNodeStats};
use std::{collections::HashMap, sync::Arc};
use url::Url;

use crate::internal::bucket::replication::{Config, StatusType};

const TARGET_ARN: &str = "arn:s3lite:replication::photos-west:photos";
const TARGET_ENDPOINT: &str = "https://west.example.test:9000";

struct ReplicationReport;

s3lite_service_core::impl_hub_any!(ReplicationReport);

#[async_trait::async_trait]
impl ReplicationStatsReports for ReplicationReport {
    fn get_all(&self) -> HashMap<String, BucketReplicationStats> {
        panic!("a scrape reads the latest replication sample")
    }

    fn get_value(&self, _: &str) -> BucketReplicationStats {
        panic!("a scrape reads the latest replication sample")
    }

    async fn get_all_latest(
        &self,
        buckets_usage: &HashMap<String, BucketUsageInfo>,
    ) -> Option<HashMap<String, BucketStats>> {
        assert_eq!(buckets_usage["photos"].size, 512);
        Some(HashMap::from([(
            "photos".into(),
            self.get_latest_replication_stats("photos").await,
        )]))
    }

    async fn get_latest_replication_stats(&self, bucket: &str) -> BucketStats {
        assert_eq!(bucket, "photos");
        BucketStats {
            replication_stats: BucketReplicationStats {
                replicated_size: 128,
                replica_size: 64,
                stats: HashMap::from([(
                    TARGET_ARN.into(),
                    BucketReplicationStat {
                        replicated_count: 2,
                        replicated_size: 128,
                        ..Default::default()
                    },
                )]),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn get_sr_metrics_for_node(&self) -> SRMetricsSummary {
        panic!("bucket replication is configured without site replication")
    }
}

impl ReplicationNodeQueueStats for ReplicationReport {
    fn get_node_queue_stats(&self, _: &str) -> ReplQNodeStats {
        panic!("the scrape reads node-wide replication queues")
    }

    fn get_node_queue_stats_summary(&self) -> ReplQNodeStats {
        let mut stats = ReplQNodeStats::default();
        stats.active_workers.curr = 3;
        stats.q_stats.curr.count = 2.0;
        stats.q_stats.curr.bytes = 512.0;
        stats
    }

    fn get_proxy_stats(&self, _: &str) -> ProxyMetric {
        panic!("the scrape reads the combined replication report")
    }

    fn inc_proxy(&self, _: &str, _: ReplProxyAPI, _: bool) {
        panic!("a scrape must not mutate replication statistics")
    }
}

#[async_trait::async_trait]
impl ReplicationStatsUpdates for ReplicationReport {
    async fn update(&self, _: &str, _: &ReplicatedTargetInfo, _: StatusType, _: StatusType) {
        panic!("a scrape must not mutate replication statistics")
    }

    fn update_replica_stat(&self, _: &str, _: i64) {
        panic!("a scrape must not mutate replication statistics")
    }

    fn delete(&self, _: &str) {
        panic!("a scrape must not mutate replication statistics")
    }

    async fn track_ewma(&self) {
        panic!("a scrape must not mutate replication statistics")
    }

    fn update_moving_avg(&self) {
        panic!("a scrape must not mutate replication statistics")
    }
}

struct TargetHealth;

s3lite_service_core::impl_hub_any!(TargetHealth);

impl RemoteTargetHealth for TargetHealth {
    fn is_offline(&self, _: &Url) -> bool {
        panic!("a scrape reads a health snapshot")
    }

    fn mark_offline(&self, _: &Url) {
        panic!("a scrape must not mutate target health")
    }

    fn health_stats(&self) -> HashMap<String, EpHealth> {
        HashMap::from([(
            TARGET_ENDPOINT.into(),
            EpHealth {
                online: true,
                ..Default::default()
            },
        )])
    }
}

impl RemoteTargetCatalog for TargetHealth {
    fn list_targets(&self, _: &Ctx, _: &str, _: &str) -> Vec<BucketTarget> {
        panic!("a scrape reads a health snapshot")
    }

    fn list_bucket_targets(&self, _: &Ctx, _: &str) -> Result<BucketTargets> {
        panic!("a scrape reads a health snapshot")
    }

    fn get_remote_bucket_target_by_arn(&self, _: &Ctx, _: &str, _: &str) -> BucketTarget {
        panic!("a scrape reads a health snapshot")
    }

    fn get_remote_target_client(&self, _: &str, _: &str) -> Option<Arc<TargetClient>> {
        panic!("a scrape must not contact remote targets")
    }

    fn get_remote_arn(&self, _: &str, _: Option<&BucketTarget>, _: &str) -> (String, bool) {
        panic!("a scrape reads a health snapshot")
    }
}

#[async_trait::async_trait]
impl RemoteTargetAdministration for TargetHealth {
    async fn set_target(&self, _: &Ctx, _: &str, _: &BucketTarget, _: bool) -> Result<()> {
        panic!("a scrape must not edit targets")
    }

    async fn remove_target(&self, _: &Ctx, _: &str, _: &str) -> Result<()> {
        panic!("a scrape must not edit targets")
    }

    fn update_all_targets(&self, _: &str, _: Option<&BucketTargets>) {
        panic!("a scrape must not edit targets")
    }

    fn set(&self, _: &str, _: &BucketMetadata) {
        panic!("a scrape must not edit targets")
    }

    fn delete(&self, _: &str) {
        panic!("a scrape must not edit targets")
    }
}

impl SitePeerTargetArns for TargetHealth {
    fn get_remote_arn_for_peer(&self, _: &str, _: &PeerInfo) -> String {
        panic!("site replication is disabled")
    }
}

impl RemoteTargetLocks for TargetHealth {
    fn r_lock(&self) -> parking_lot::RwLockReadGuard<'_, ()> {
        panic!("a scrape reads a health snapshot")
    }

    fn lock_exclusive(&self) -> parking_lot::RwLockWriteGuard<'_, ()> {
        panic!("a scrape reads a health snapshot")
    }
}

#[async_trait::async_trait]
impl RemoteTargetValidation for TargetHealth {
    async fn validate_replication_destination(
        &self,
        _: &Ctx,
        _: &str,
        _: &Config,
        _: Option<&ValidateReplicationDestinationOptions>,
    ) -> (bool, APIError) {
        panic!("a scrape must not contact remote targets")
    }
}

pub(super) fn install_replication_report(app: &AppState) {
    app.repl.replication_stats.svc_set(Some(Arc::new(ReplicationReport)));
}

#[tokio::test]
async fn v2_node_replication_reports_the_queue_and_the_remote_link_health() {
    let app = app_with_storage(None);
    install_replication_report(app);
    app.repl.bucket_target_sys.svc_set(Some(Arc::new(TargetHealth)));
    let report = get_replication_node_metrics(app, MetricsGroupOpts::default())
        .get_value()
        .await;
    assert!(
        report
            .iter()
            .any(|metric| metric.description.name == "current_active_workers" && metric.value == 3.0)
    );
    let link = report
        .iter()
        .find(|metric| metric.description.name == "link_online")
        .unwrap();
    assert_eq!(link.variable_labels["endpoint"], TARGET_ENDPOINT);
    assert_eq!(link.value, 1.0);
}

#[tokio::test]
async fn v2_site_replication_reports_zero_receipts_if_replication_is_disabled() {
    let app = app_with_storage(None);
    let report = get_replication_site_metrics(app, MetricsGroupOpts::default())
        .get_value()
        .await;
    let received = crate::get_rep_received_bytes_md(crate::CLUSTER_METRIC_NAMESPACE.get().into());
    let sample = report
        .iter()
        .find(|metric| metric.description.name == received.name)
        .unwrap();
    assert_eq!(sample.value, 0.0);
    assert!(sample.variable_labels.is_empty());
}

#[tokio::test]
async fn v2_site_replication_reports_the_receipts_supplied_by_the_site() {
    let app = app_with_storage(None);
    super::site::enable_site_replication(app);
    let report = get_replication_site_metrics(app, MetricsGroupOpts::default())
        .get_value()
        .await;
    for (description, value) in [
        (
            crate::get_rep_received_bytes_md(crate::CLUSTER_METRIC_NAMESPACE.get().into()),
            2048.0,
        ),
        (
            crate::get_rep_received_operations_md(crate::CLUSTER_METRIC_NAMESPACE.get().into()),
            2.0,
        ),
    ] {
        let sample = report
            .iter()
            .find(|metric| metric.description.name == description.name)
            .unwrap();
        assert_eq!(sample.value, value);
        assert!(sample.variable_labels.is_empty());
    }
}

#[test]
fn v3_bucket_replication_leaves_out_bucket_replication_in_site_mode() {
    let app = app_with_storage(Some(PHOTOS_SCAN));
    super::site::enable_site_replication(app);
    let groups = new_metric_groups(app);
    let buckets = &groups.bucket_mg_map[&crate::BUCKET_REPLICATION_COLLECTOR_PATH];
    let unlock = buckets.lock_and_set_buckets(vec!["photos".into()]);
    let samples = buckets.collect_samples();
    unlock();
    assert!(samples.is_empty());
}

#[test]
fn registered_v3_replication_groups_report_queue_and_target_totals() {
    let app = app_with_storage(Some(PHOTOS_SCAN));
    install_replication_report(app);
    let groups = new_metric_groups(app);
    let queue = &groups.mg_map[&crate::REPLICATION_COLLECTOR_PATH];
    let name = queue.metric_fqn("current_active_workers");
    let samples = queue.collect_samples();
    assert_eq!(samples.iter().find(|sample| sample.name == name).unwrap().value, 3.0);

    let buckets = &groups.bucket_mg_map[&crate::BUCKET_REPLICATION_COLLECTOR_PATH];
    let unlock = buckets.lock_and_set_buckets(vec!["photos".into(), "unreplicated".into()]);
    let samples = buckets.collect_samples();
    unlock();
    let name = buckets.metric_fqn("sent_bytes");
    let sent = samples.iter().find(|sample| sample.name == name).unwrap();
    assert_eq!(sent.value, 128.0);
    assert!(
        sent.labels
            .iter()
            .any(|(label, value)| label == "bucket" && value == "photos")
    );
    assert!(
        sent.labels
            .iter()
            .any(|(label, value)| label == "targetArn" && value == TARGET_ARN)
    );
}
