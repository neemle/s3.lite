//! Narrow ports of the replication statistics (DOS-102): what the admin API, the metrics collectors, the object layer and the workers ask of them.
#![warn(unused_must_use)]
use async_trait::async_trait;
use crate::cmd::replication_types::{ReplProxyAPI, ReplicatedTargetInfo};
use crate::cmd::site_replication_types::SRMetricsSummary;
use s3lite_admin_types::ProxyMetric;
use s3lite_host_ports::hub_any::HubAny;
use s3lite_types::cmd::{BucketReplicationStats, BucketStats, ReplQNodeStats};
use s3lite_types::cmd::data_usage_utils::BucketUsageInfo;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::internal::bucket::replication;
use std::collections::HashMap;

/// The replication figures of a bucket, of all buckets and of the site.
#[async_trait::async_trait]
pub trait ReplicationStatsReports: Send + Sync {
    fn get_all(&self) -> HashMap<String, BucketReplicationStats>;
    fn get_value(&self, bucket: &str) -> BucketReplicationStats;
    async fn get_all_latest(&self, buckets_usage: &HashMap<String, BucketUsageInfo>) -> Option<HashMap<String, BucketStats>>;
    async fn get_latest_replication_stats(&self, bucket: &str) -> BucketStats;
    fn get_sr_metrics_for_node(&self) -> SRMetricsSummary;
}

/// Queue and proxy figures of this node.
pub trait ReplicationNodeQueueStats: Send + Sync {
    fn get_node_queue_stats(&self, bucket: &str) -> ReplQNodeStats;
    fn get_node_queue_stats_summary(&self) -> ReplQNodeStats;
    fn get_proxy_stats(&self, bucket: &str) -> ProxyMetric;
    fn inc_proxy(&self, bucket: &str, api: ReplProxyAPI, is_err: bool);
}

/// What the replication workers and the object layer record.
#[async_trait::async_trait]
pub trait ReplicationStatsUpdates: Send + Sync {
    async fn update(&self, bucket: &str, target: &ReplicatedTargetInfo, status: replication::StatusType, prev_status: replication::StatusType);
    fn update_replica_stat(&self, bucket: &str, n: i64);
    fn delete(&self, bucket: &str);
    async fn track_ewma(&self);
    fn update_moving_avg(&self);
}

/// Everything the hub offers, as the one object the process state holds; consumers upcast it to the narrow trait they need.
pub trait ReplicationStatsHandle: HubAny + ReplicationStatsReports + ReplicationNodeQueueStats + ReplicationStatsUpdates + Send + Sync {}

impl<T: HubAny + ReplicationStatsReports + ReplicationNodeQueueStats + ReplicationStatsUpdates + Send + Sync> ReplicationStatsHandle for T {}
