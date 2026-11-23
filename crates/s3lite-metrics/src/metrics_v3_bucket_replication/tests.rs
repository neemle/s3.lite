//! The v3 replication metrics of a bucket: what it replicated to each of its targets and what it proxied.
use crate::metrics_v3_bucket_replication::set_bucket_replication_metrics;
use crate::metrics;
use s3lite_admin_types::ProxyMetric;
use s3lite_service_core::cmd::BucketConfigUpdates;
use s3lite_service_core::cmd::hub_ports::ReplicationStatsUpdates;
use base64::Engine as _;
use crate::ReaderPtr as _;
use crate::ReqInfoPtr as _;
use crate::Store as _;
use crate::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use s3lite_service_core::cmd::AppState;
use crate::BUCKET_REPLICATION_COLLECTOR_PATH;
use s3lite_types::cmd::BucketReplicationStat;
use s3lite_types::cmd::BucketStats;
use std::time::Duration;
use s3lite_service_core::cmd::MetricValues;
use crate::new_metric_groups;
use s3lite_service_core::cmd::new_metric_values;
use s3lite_admin_types as admin_types;

fn values_of(group_metrics: &MetricValues, name: &str) -> Vec<f64> {
    group_metrics.values.get(name).map(|samples| samples.iter().map(|sample| sample.value).collect()).unwrap_or_default()
}

fn fresh() -> MetricValues {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let collection = new_metric_groups(app);
    new_metric_values(collection.bucket_mg_map[&BUCKET_REPLICATION_COLLECTOR_PATH].descriptor_map.clone())
}

fn stats_with_target() -> BucketStats {
    let mut stats = BucketStats::default();
    stats.proxy_stats = ProxyMetric { get_total: 1, head_total: 2, put_tag_total: 3, get_tag_total: 4, rmv_tag_total: 5, get_failed_total: 6, head_failed_total: 7, put_tag_failed_total: 8, get_tag_failed_total: 9, rmv_tag_failed_total: 10 };
    let mut target = BucketReplicationStat { replicated_size: 5_000, replicated_count: 5, ..Default::default() };
    target.failed.last_minute = admin_types::RStat { count: 1.0, bytes: 10 };
    target.failed.last_hour = admin_types::RStat { count: 2.0, bytes: 20 };
    target.failed.totals = admin_types::RStat { count: 3.0, bytes: 30 };
    target.latency.update(5_000, Duration::from_millis(40));
    stats.replication_stats.stats.insert("arn:minio:replication::1:dest".to_string(), target);
    stats
}

#[test]
fn a_target_that_replicated_is_reported_with_its_volume_failures_proxies_and_latency() {
    let mut metrics = fresh();
    set_bucket_replication_metrics(&mut metrics, "alpha", &stats_with_target());
    assert_eq!((values_of(&metrics, "sent_bytes"), values_of(&metrics, "sent_count")), (vec![5_000.0], vec![5.0]));
    assert_eq!((values_of(&metrics, "last_minute_failed_bytes"), values_of(&metrics, "last_hour_failed_count"), values_of(&metrics, "total_failed_count")), (vec![10.0], vec![2.0], vec![3.0]));
    assert_eq!((values_of(&metrics, "proxied_get_requests_total"), values_of(&metrics, "proxied_delete_tagging_requests_failures")), (vec![1.0], vec![10.0]));
    let latency = &metrics.values["latency_ms"];
    assert!(latency.iter().all(|sample| sample.labels["operation"] == "upload" && sample.labels["bucket"] == "alpha"));
    assert!(latency.iter().any(|sample| sample.value == 40.0), "the 5000 byte upload took 40ms");
    assert_eq!(metrics.values["sent_bytes"][0].labels["targetArn"], "arn:minio:replication::1:dest");
}

#[test]
fn a_bucket_whose_targets_replicated_nothing_reports_nothing() {
    let mut stats = stats_with_target();
    stats.replication_stats.stats.insert("arn:minio:replication::1:dest".to_string(), BucketReplicationStat::default());
    let mut metrics = fresh();
    set_bucket_replication_metrics(&mut metrics, "alpha", &stats);
    assert!(metrics.values.is_empty());
}
