use std::sync::Arc;
use crate::{
    BucketMetadataBroadcast, BucketStats, BucketStatsMap, ClusterDiagnostics,
    ClusterHardwareInfo, ClusterMetricStreams, ClusterStorageInfo, ClusterSystemInfo,
    ClusterUsageReports, CollectMetricsOpts, DailyAllTierStats, IAMUserType,
    IamAccountPeerBroadcast, IamPeerBroadcast, MetricV2, NotificationPeerErr, ObjectLayer,
    PeerDirectory, PeerLocks, PoolTopologyBroadcast, RealtimeMetrics, SRMetricsSummary,
    ServiceControlBroadcast, ServiceSignal, SpeedTestOpts, SpeedTestResult, StorageInfo,
    admin_types,
};
use crate::prelude::Error;
use s3lite_ctx::Ctx;
use tokio::sync::mpsc;
use s3lite_time::Timestamp;
use crate::internal::bucket::bandwidth;
use std::time::Duration;
use s3lite_rpc_client::cmd::PeerRESTClient;
use crate::notification::notification_deps::NotificationDeps;

// github.com/klauspost/compress/zip

// This file contains peer related notifications. For sending notifications to
// external systems, see event-notification.go

// NotificationSys - notification system.
pub struct NotificationSys {
    pub peer_clients: Vec<Arc<PeerRESTClient>>,    // Excludes self
    pub all_peer_clients: Vec<Option<Arc<PeerRESTClient>>>, // Includes nil client for self
    // The state the system reports on and reaches into (bucket metadata, targets, replication, runtime, telemetry).
    pub deps: NotificationDeps,
}

#[async_trait::async_trait]
impl IamPeerBroadcast for NotificationSys {
    async fn delete_policy(&self, ctx: &Ctx, policy_name: &str) -> Vec<NotificationPeerErr> {
        NotificationSys::delete_policy(self, ctx, policy_name).await
    }
    async fn load_policy(&self, ctx: &Ctx, policy_name: &str) -> Vec<NotificationPeerErr> {
        NotificationSys::load_policy(self, ctx, policy_name).await
    }
    async fn load_policy_mapping(&self, ctx: &Ctx, user_or_group: &str, user_type: IAMUserType, is_group: bool) -> Vec<NotificationPeerErr> {
        NotificationSys::load_policy_mapping(self, ctx, user_or_group, user_type, is_group).await
    }
    async fn delete_user(&self, ctx: &Ctx, access_key: &str) -> Vec<NotificationPeerErr> {
        NotificationSys::delete_user(self, ctx, access_key).await
    }
    async fn load_user_by_access_key(&self, ctx: &Ctx, access_key: &str, temp: bool) -> Vec<NotificationPeerErr> {
        NotificationSys::load_user_by_access_key(self, ctx, access_key, temp).await
    }
}

#[async_trait::async_trait]
impl IamAccountPeerBroadcast for NotificationSys {
    async fn load_group(&self, ctx: &Ctx, group: &str) -> Vec<NotificationPeerErr> {
        NotificationSys::load_group(self, ctx, group).await
    }
    async fn delete_service_account(&self, ctx: &Ctx, access_key: &str) -> Vec<NotificationPeerErr> {
        NotificationSys::delete_service_account(self, ctx, access_key).await
    }
    async fn load_service_account(&self, ctx: &Ctx, access_key: &str) -> Vec<NotificationPeerErr> {
        NotificationSys::load_service_account(self, ctx, access_key).await
    }
}

#[async_trait::async_trait]
impl BucketMetadataBroadcast for NotificationSys {
    async fn load_bucket_metadata(&self, ctx: &Ctx, bucket_name: &str) {
        NotificationSys::load_bucket_metadata(self, ctx, bucket_name).await
    }
    async fn delete_bucket_metadata(&self, ctx: &Ctx, bucket_name: &str) {
        NotificationSys::delete_bucket_metadata(self, ctx, bucket_name).await
    }
    async fn load_transition_tier_config(&self, ctx: &Ctx) {
        NotificationSys::load_transition_tier_config(self, ctx).await
    }
    async fn delete_upload_id(&self, ctx: &Ctx, upload_id: &str) {
        NotificationSys::delete_upload_id(self, ctx, upload_id).await
    }
}

#[async_trait::async_trait]
impl PoolTopologyBroadcast for NotificationSys {
    async fn reload_pool_meta(&self, ctx: &Ctx) {
        NotificationSys::reload_pool_meta(self, ctx).await
    }
    async fn stop_rebalance(&self, ctx: &Ctx) {
        NotificationSys::stop_rebalance(self, ctx).await
    }
    async fn load_rebalance_meta(&self, ctx: &Ctx, start_rebalance: bool) {
        NotificationSys::load_rebalance_meta(self, ctx, start_rebalance).await
    }
}

#[async_trait::async_trait]
impl ServiceControlBroadcast for NotificationSys {
    async fn signal_config_reload(&self, sub_sys: &str) -> Vec<NotificationPeerErr> {
        NotificationSys::signal_config_reload(self, sub_sys).await
    }
    async fn signal_service_v2(&self, signal: ServiceSignal, dry_run: bool, exec_at: Option<Timestamp>) -> Vec<NotificationPeerErr> {
        NotificationSys::signal_service_v2(self, signal, dry_run, exec_at).await
    }
    async fn service_freeze(&self, _ctx: &Ctx, freeze: bool) -> Vec<NotificationPeerErr> {
        NotificationSys::service_freeze(self, _ctx, freeze).await
    }
    async fn reload_site_replication_config(&self, ctx: &Ctx) -> Vec<Option<Error>> {
        NotificationSys::reload_site_replication_config(self, ctx).await
    }
}

#[async_trait::async_trait]
impl ClusterUsageReports for NotificationSys {
    async fn get_cluster_all_bucket_stats(&self, ctx: &Ctx) -> Vec<BucketStatsMap> {
        NotificationSys::get_cluster_all_bucket_stats(self, ctx).await
    }
    async fn get_cluster_bucket_stats(&self, ctx: &Ctx, bucket_name: &str) -> Vec<BucketStats> {
        NotificationSys::get_cluster_bucket_stats(self, ctx, bucket_name).await
    }
    async fn get_cluster_site_metrics(&self, ctx: &Ctx) -> Vec<SRMetricsSummary> {
        NotificationSys::get_cluster_site_metrics(self, ctx).await
    }
    async fn get_last_day_tier_stats(&self, ctx: &Ctx) -> DailyAllTierStats {
        NotificationSys::get_last_day_tier_stats(self, ctx).await
    }
    async fn get_bandwidth_reports(&self, ctx: &Ctx, buckets: &[String]) -> bandwidth::BucketBandwidthReport {
        NotificationSys::get_bandwidth_reports(self, ctx, buckets).await
    }
}

#[async_trait::async_trait]
impl ClusterMetricStreams for NotificationSys {
    async fn get_metrics(&self, ctx: &Ctx, metric_type: admin_types::MetricType, options: CollectMetricsOpts) -> Vec<RealtimeMetrics> {
        NotificationSys::get_metrics(self, ctx, metric_type, options).await
    }
    async fn get_resource_metrics(&self, ctx: &Ctx) -> Option<mpsc::Receiver<MetricV2>> {
        NotificationSys::get_resource_metrics(self, ctx).await
    }
    async fn get_bucket_metrics(&self, ctx: &Ctx) -> Option<mpsc::Receiver<MetricV2>> {
        NotificationSys::get_bucket_metrics(self, ctx).await
    }
    async fn get_cluster_metrics(&self, ctx: &Ctx) -> Option<mpsc::Receiver<MetricV2>> {
        NotificationSys::get_cluster_metrics(self, ctx).await
    }
    async fn get_replication_mrf(&self, ctx: &Ctx, bucket: &str, node: &str) -> mpsc::Receiver<admin_types::ReplicationMRF> {
        NotificationSys::get_replication_mrf(self, ctx, bucket, node).await
    }
}

#[async_trait::async_trait]
impl ClusterHardwareInfo for NotificationSys {
    async fn get_cp_us(&self, ctx: &Ctx) -> Vec<admin_types::CPUs> {
        NotificationSys::get_cp_us(self, ctx).await
    }
    async fn get_net_info(&self, ctx: &Ctx) -> Vec<admin_types::NetInfo> {
        NotificationSys::get_net_info(self, ctx).await
    }
    async fn get_partitions(&self, ctx: &Ctx) -> Vec<admin_types::Partitions> {
        NotificationSys::get_partitions(self, ctx).await
    }
    async fn get_os_info(&self, ctx: &Ctx) -> Vec<admin_types::OSInfo> {
        NotificationSys::get_os_info(self, ctx).await
    }
    async fn get_mem_info(&self, ctx: &Ctx) -> Vec<admin_types::MemInfo> {
        NotificationSys::get_mem_info(self, ctx).await
    }
}

#[async_trait::async_trait]
impl ClusterSystemInfo for NotificationSys {
    async fn get_proc_info(&self, ctx: &Ctx) -> Vec<admin_types::ProcInfo> {
        NotificationSys::get_proc_info(self, ctx).await
    }
    async fn get_sys_config(&self, ctx: &Ctx) -> Vec<admin_types::SysConfig> {
        NotificationSys::get_sys_config(self, ctx).await
    }
    async fn get_sys_services(&self, ctx: &Ctx) -> Vec<admin_types::SysServices> {
        NotificationSys::get_sys_services(self, ctx).await
    }
    async fn get_sys_errors(&self, ctx: &Ctx) -> Vec<admin_types::SysErrors> {
        NotificationSys::get_sys_errors(self, ctx).await
    }
    async fn server_info(&self, ctx: &Ctx, metrics: bool) -> Vec<admin_types::ServerProperties> {
        NotificationSys::server_info(self, ctx, metrics).await
    }
}

#[async_trait::async_trait]
impl ClusterStorageInfo for NotificationSys {
    async fn storage_info(&self, ctx: &Ctx, obj_layer: &dyn ObjectLayer, metrics: bool) -> StorageInfo {
        NotificationSys::storage_info(self, ctx, obj_layer, metrics).await
    }
    async fn background_heal_status(&self, ctx: &Ctx) -> (Vec<admin_types::BgHealState>, Vec<NotificationPeerErr>) {
        NotificationSys::background_heal_status(self, ctx).await
    }
    async fn get_locks(&self, ctx: &Ctx, host: &str) -> Vec<Option<PeerLocks>> {
        NotificationSys::get_locks(self, ctx, host).await
    }
}

#[async_trait::async_trait]
impl ClusterDiagnostics for NotificationSys {
    async fn netperf(&self, ctx: &Ctx, duration: Duration) -> Vec<admin_types::NetperfNodeResult> {
        NotificationSys::netperf(self, ctx, duration).await
    }
    async fn speed_test(&self, ctx: &Ctx, sopts: SpeedTestOpts) -> Vec<SpeedTestResult> {
        NotificationSys::speed_test(self, ctx, sopts).await
    }
    async fn drive_speed_test(&self, ctx: &Ctx, options: admin_types::DriveSpeedTestOpts) -> mpsc::Receiver<admin_types::DriveSpeedTestResult> {
        NotificationSys::drive_speed_test(self, ctx, options).await
    }
}

impl PeerDirectory for NotificationSys {
    fn peer_clients(&self) -> &[Arc<PeerRESTClient>] {
        &self.peer_clients
    }
    fn rest_client_from_hash(&self, text: &str) -> Option<Arc<PeerRESTClient>> {
        NotificationSys::rest_client_from_hash(self, text)
    }
    fn get_peer_online_count(&self) -> (i32, i32) {
        NotificationSys::get_peer_online_count(self)
    }
}
