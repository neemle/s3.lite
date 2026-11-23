//! Narrow ports of the cluster notification system (DOS-105): what IAM, the bucket layer, the pools and the admin API ask of the peers.
#![warn(unused_must_use)]
use anyhow::Error;
use async_trait::async_trait;
use crate::cmd::batch_types::RealtimeMetrics;
use crate::cmd::hub_ports::notification_types::NotificationPeerErr;
use crate::cmd::lowered::{PeerLocks, SpeedTestOpts, SpeedTestResult, drive_speed_test, netperf};
use crate::cmd::service::ServiceSignal;
use crate::cmd::site_replication_types::SRMetricsSummary;
use s3lite_host_ports::hub_any::HubAny;
use s3lite_metrics_types::{CollectMetricsOpts, DailyAllTierStats, MetricV2};
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_types::cmd::{BucketStats, BucketStatsMap, StorageInfo};
use s3lite_types::reloc::iam::IAMUserType;
use std::sync::Arc;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::admin_types;
use crate::internal::bucket::bandwidth;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::time::Duration;
use tokio::sync::mpsc;
use s3lite_rpc_client::cmd::PeerRESTClient;

/// Tell the peers that an IAM entry changed so they reload it (IAM calls this after every write).
#[async_trait::async_trait]
pub trait IamPeerBroadcast: Send + Sync {
    async fn delete_policy(&self, ctx: &Ctx, policy_name: &str) -> Vec<NotificationPeerErr>;
    async fn load_policy(&self, ctx: &Ctx, policy_name: &str) -> Vec<NotificationPeerErr>;
    async fn load_policy_mapping(&self, ctx: &Ctx, user_or_group: &str, user_type: IAMUserType, is_group: bool) -> Vec<NotificationPeerErr>;
    async fn delete_user(&self, ctx: &Ctx, access_key: &str) -> Vec<NotificationPeerErr>;
    async fn load_user_by_access_key(&self, ctx: &Ctx, access_key: &str, temp: bool) -> Vec<NotificationPeerErr>;
}

/// Group and service-account flavour of the IAM broadcast.
#[async_trait::async_trait]
pub trait IamAccountPeerBroadcast: Send + Sync {
    async fn load_group(&self, ctx: &Ctx, group: &str) -> Vec<NotificationPeerErr>;
    async fn delete_service_account(&self, ctx: &Ctx, access_key: &str) -> Vec<NotificationPeerErr>;
    async fn load_service_account(&self, ctx: &Ctx, access_key: &str) -> Vec<NotificationPeerErr>;
}

/// Tell the peers that bucket-level state changed.
#[async_trait::async_trait]
pub trait BucketMetadataBroadcast: Send + Sync {
    async fn load_bucket_metadata(&self, ctx: &Ctx, bucket_name: &str);
    async fn delete_bucket_metadata(&self, ctx: &Ctx, bucket_name: &str);
    async fn load_transition_tier_config(&self, ctx: &Ctx);
    async fn delete_upload_id(&self, ctx: &Ctx, upload_id: &str);
}

/// Pool metadata, rebalance and decommission signals to the peers.
#[async_trait::async_trait]
pub trait PoolTopologyBroadcast: Send + Sync {
    async fn reload_pool_meta(&self, ctx: &Ctx);
    async fn stop_rebalance(&self, ctx: &Ctx);
    async fn load_rebalance_meta(&self, ctx: &Ctx, start_rebalance: bool);
}

/// Admin service control (config reload, restart/stop signals, freeze) and site replication reload.
#[async_trait::async_trait]
pub trait ServiceControlBroadcast: Send + Sync {
    async fn signal_config_reload(&self, sub_sys: &str) -> Vec<NotificationPeerErr>;
    async fn signal_service_v2(&self, signal: ServiceSignal, dry_run: bool, exec_at: Option<Timestamp>) -> Vec<NotificationPeerErr>;
    async fn service_freeze(&self, _ctx: &Ctx, freeze: bool) -> Vec<NotificationPeerErr>;
    async fn reload_site_replication_config(&self, ctx: &Ctx) -> Vec<Option<Error>>;
}

/// What the whole cluster reports about buckets, tiers, bandwidth and site replication.
#[async_trait::async_trait]
pub trait ClusterUsageReports: Send + Sync {
    async fn get_cluster_all_bucket_stats(&self, ctx: &Ctx) -> Vec<BucketStatsMap>;
    async fn get_cluster_bucket_stats(&self, ctx: &Ctx, bucket_name: &str) -> Vec<BucketStats>;
    async fn get_cluster_site_metrics(&self, ctx: &Ctx) -> Vec<SRMetricsSummary>;
    async fn get_last_day_tier_stats(&self, ctx: &Ctx) -> DailyAllTierStats;
    async fn get_bandwidth_reports(&self, ctx: &Ctx, buckets: &[String]) -> bandwidth::BucketBandwidthReport;
}

/// Metric streams and realtime metrics of all nodes.
#[async_trait::async_trait]
pub trait ClusterMetricStreams: Send + Sync {
    async fn get_metrics(&self, ctx: &Ctx, metric_type: admin_types::MetricType, options: CollectMetricsOpts) -> Vec<RealtimeMetrics>;
    async fn get_resource_metrics(&self, ctx: &Ctx) -> Option<mpsc::Receiver<MetricV2>>;
    async fn get_bucket_metrics(&self, ctx: &Ctx) -> Option<mpsc::Receiver<MetricV2>>;
    async fn get_cluster_metrics(&self, ctx: &Ctx) -> Option<mpsc::Receiver<MetricV2>>;
    async fn get_replication_mrf(&self, ctx: &Ctx, bucket: &str, node: &str) -> mpsc::Receiver<admin_types::ReplicationMRF>;
}

/// Hardware facts of all nodes (admin info).
#[async_trait::async_trait]
pub trait ClusterHardwareInfo: Send + Sync {
    async fn get_cp_us(&self, ctx: &Ctx) -> Vec<admin_types::CPUs>;
    async fn get_net_info(&self, ctx: &Ctx) -> Vec<admin_types::NetInfo>;
    async fn get_partitions(&self, ctx: &Ctx) -> Vec<admin_types::Partitions>;
    async fn get_os_info(&self, ctx: &Ctx) -> Vec<admin_types::OSInfo>;
    async fn get_mem_info(&self, ctx: &Ctx) -> Vec<admin_types::MemInfo>;
}

/// System facts of all nodes (admin info).
#[async_trait::async_trait]
pub trait ClusterSystemInfo: Send + Sync {
    async fn get_proc_info(&self, ctx: &Ctx) -> Vec<admin_types::ProcInfo>;
    async fn get_sys_config(&self, ctx: &Ctx) -> Vec<admin_types::SysConfig>;
    async fn get_sys_services(&self, ctx: &Ctx) -> Vec<admin_types::SysServices>;
    async fn get_sys_errors(&self, ctx: &Ctx) -> Vec<admin_types::SysErrors>;
    async fn server_info(&self, ctx: &Ctx, metrics: bool) -> Vec<admin_types::ServerProperties>;
}

/// Storage, heal and lock state of all nodes.
#[async_trait::async_trait]
pub trait ClusterStorageInfo: Send + Sync {
    async fn storage_info(&self, ctx: &Ctx, obj_layer: &dyn ObjectLayer, metrics: bool) -> StorageInfo;
    async fn background_heal_status(&self, ctx: &Ctx) -> (Vec<admin_types::BgHealState>, Vec<NotificationPeerErr>);
    async fn get_locks(&self, ctx: &Ctx, host: &str) -> Vec<Option<PeerLocks>>;
}

/// Network and drive speed tests across the cluster.
#[async_trait::async_trait]
pub trait ClusterDiagnostics: Send + Sync {
    async fn netperf(&self, ctx: &Ctx, duration: Duration) -> Vec<admin_types::NetperfNodeResult>;
    async fn speed_test(&self, ctx: &Ctx, sopts: SpeedTestOpts) -> Vec<SpeedTestResult>;
    async fn drive_speed_test(&self, ctx: &Ctx, options: admin_types::DriveSpeedTestOpts) -> mpsc::Receiver<admin_types::DriveSpeedTestResult>;
}

/// The peers themselves (who is there, who answers), for the code that talks to one peer directly.
pub trait PeerDirectory: Send + Sync {
    /// The clients of all other nodes (this node excluded).
    fn peer_clients(&self) -> &[Arc<PeerRESTClient>];
    /// The client of the peer a text (a path, an id) hashes to, `None` when it hashes to this node.
    fn rest_client_from_hash(&self, text: &str) -> Option<Arc<PeerRESTClient>>;
    /// (online, offline) peer counts.
    fn get_peer_online_count(&self) -> (i32, i32);
}

/// Everything the hub offers, as the one object the process state holds; consumers upcast it to the narrow trait they need.
pub trait NotificationHandle: HubAny + PeerDirectory + IamPeerBroadcast + IamAccountPeerBroadcast + BucketMetadataBroadcast + PoolTopologyBroadcast + ServiceControlBroadcast + ClusterUsageReports + ClusterMetricStreams + ClusterHardwareInfo + ClusterSystemInfo + ClusterStorageInfo + ClusterDiagnostics + Send + Sync {}

impl<T: HubAny + PeerDirectory + IamPeerBroadcast + IamAccountPeerBroadcast + BucketMetadataBroadcast + PoolTopologyBroadcast + ServiceControlBroadcast + ClusterUsageReports + ClusterMetricStreams + ClusterHardwareInfo + ClusterSystemInfo + ClusterStorageInfo + ClusterDiagnostics + Send + Sync> NotificationHandle for T {}
