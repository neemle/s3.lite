//! The answers of the hub while it is not configured (a deployment without it, a bare test state).
#![warn(unused_must_use)]
use super::super::*;
use s3lite_rpc_client::cmd::PeerRESTClient;
use crate::prelude::*;
use crate::admin_types;
use crate::internal::bucket::bandwidth;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::time::Duration;
use tokio::sync::mpsc;

/// There are no peer nodes.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoPeers;

#[async_trait::async_trait]
impl IamPeerBroadcast for NoPeers {
    async fn delete_policy(&self, ctx: &Ctx, policy_name: &str) -> Vec<NotificationPeerErr> {
        Vec::new()
    }
    async fn load_policy(&self, ctx: &Ctx, policy_name: &str) -> Vec<NotificationPeerErr> {
        Vec::new()
    }
    async fn load_policy_mapping(&self, ctx: &Ctx, user_or_group: &str, user_type: IAMUserType, is_group: bool) -> Vec<NotificationPeerErr> {
        Vec::new()
    }
    async fn delete_user(&self, ctx: &Ctx, access_key: &str) -> Vec<NotificationPeerErr> {
        Vec::new()
    }
    async fn load_user_by_access_key(&self, ctx: &Ctx, access_key: &str, temp: bool) -> Vec<NotificationPeerErr> {
        Vec::new()
    }
}

#[async_trait::async_trait]
impl IamAccountPeerBroadcast for NoPeers {
    async fn load_group(&self, ctx: &Ctx, group: &str) -> Vec<NotificationPeerErr> {
        Vec::new()
    }
    async fn delete_service_account(&self, ctx: &Ctx, access_key: &str) -> Vec<NotificationPeerErr> {
        Vec::new()
    }
    async fn load_service_account(&self, ctx: &Ctx, access_key: &str) -> Vec<NotificationPeerErr> {
        Vec::new()
    }
}

#[async_trait::async_trait]
impl BucketMetadataBroadcast for NoPeers {
    async fn load_bucket_metadata(&self, ctx: &Ctx, bucket_name: &str) {}
    async fn delete_bucket_metadata(&self, ctx: &Ctx, bucket_name: &str) {}
    async fn load_transition_tier_config(&self, ctx: &Ctx) {}
    async fn delete_upload_id(&self, ctx: &Ctx, upload_id: &str) {}
}

#[async_trait::async_trait]
impl PoolTopologyBroadcast for NoPeers {
    async fn reload_pool_meta(&self, ctx: &Ctx) {}
    async fn stop_rebalance(&self, ctx: &Ctx) {}
    async fn load_rebalance_meta(&self, ctx: &Ctx, start_rebalance: bool) {}
}

#[async_trait::async_trait]
impl ServiceControlBroadcast for NoPeers {
    async fn signal_config_reload(&self, sub_sys: &str) -> Vec<NotificationPeerErr> {
        Vec::new()
    }
    async fn signal_service_v2(&self, signal: ServiceSignal, dry_run: bool, exec_at: Option<Timestamp>) -> Vec<NotificationPeerErr> {
        Vec::new()
    }
    async fn service_freeze(&self, _ctx: &Ctx, freeze: bool) -> Vec<NotificationPeerErr> {
        Vec::new()
    }
    async fn reload_site_replication_config(&self, ctx: &Ctx) -> Vec<Option<Error>> {
        Vec::new()
    }
}

#[async_trait::async_trait]
impl ClusterUsageReports for NoPeers {
    async fn get_cluster_all_bucket_stats(&self, ctx: &Ctx) -> Vec<BucketStatsMap> {
        Vec::new()
    }
    async fn get_cluster_bucket_stats(&self, ctx: &Ctx, bucket_name: &str) -> Vec<BucketStats> {
        Vec::new()
    }
    async fn get_cluster_site_metrics(&self, ctx: &Ctx) -> Vec<SRMetricsSummary> {
        Vec::new()
    }
    async fn get_last_day_tier_stats(&self, ctx: &Ctx) -> DailyAllTierStats {
        Default::default()
    }
    async fn get_bandwidth_reports(&self, ctx: &Ctx, buckets: &[String]) -> bandwidth::BucketBandwidthReport {
        Default::default()
    }
}

#[async_trait::async_trait]
impl ClusterMetricStreams for NoPeers {
    async fn get_metrics(&self, ctx: &Ctx, metric_type: admin_types::MetricType, options: CollectMetricsOpts) -> Vec<RealtimeMetrics> {
        Vec::new()
    }
    async fn get_resource_metrics(&self, ctx: &Ctx) -> Option<mpsc::Receiver<MetricV2>> {
        None
    }
    async fn get_bucket_metrics(&self, ctx: &Ctx) -> Option<mpsc::Receiver<MetricV2>> {
        None
    }
    async fn get_cluster_metrics(&self, ctx: &Ctx) -> Option<mpsc::Receiver<MetricV2>> {
        None
    }
    async fn get_replication_mrf(&self, ctx: &Ctx, bucket: &str, node: &str) -> mpsc::Receiver<admin_types::ReplicationMRF> {
        mpsc::channel(1).1
    }
}

#[async_trait::async_trait]
impl ClusterHardwareInfo for NoPeers {
    async fn get_cp_us(&self, ctx: &Ctx) -> Vec<admin_types::CPUs> {
        Vec::new()
    }
    async fn get_net_info(&self, ctx: &Ctx) -> Vec<admin_types::NetInfo> {
        Vec::new()
    }
    async fn get_partitions(&self, ctx: &Ctx) -> Vec<admin_types::Partitions> {
        Vec::new()
    }
    async fn get_os_info(&self, ctx: &Ctx) -> Vec<admin_types::OSInfo> {
        Vec::new()
    }
    async fn get_mem_info(&self, ctx: &Ctx) -> Vec<admin_types::MemInfo> {
        Vec::new()
    }
}

#[async_trait::async_trait]
impl ClusterSystemInfo for NoPeers {
    async fn get_proc_info(&self, ctx: &Ctx) -> Vec<admin_types::ProcInfo> {
        Vec::new()
    }
    async fn get_sys_config(&self, ctx: &Ctx) -> Vec<admin_types::SysConfig> {
        Vec::new()
    }
    async fn get_sys_services(&self, ctx: &Ctx) -> Vec<admin_types::SysServices> {
        Vec::new()
    }
    async fn get_sys_errors(&self, ctx: &Ctx) -> Vec<admin_types::SysErrors> {
        Vec::new()
    }
    async fn server_info(&self, ctx: &Ctx, metrics: bool) -> Vec<admin_types::ServerProperties> {
        Vec::new()
    }
}

#[async_trait::async_trait]
impl ClusterStorageInfo for NoPeers {
    async fn storage_info(&self, ctx: &Ctx, obj_layer: &dyn ObjectLayer, metrics: bool) -> StorageInfo {
        // no peers: the drives of this node are all there are
        let local = obj_layer.local_storage_info(ctx, metrics).await;
        StorageInfo { backend: obj_layer.backend_info(), disks: local.disks, ..Default::default() }
    }
    async fn background_heal_status(&self, ctx: &Ctx) -> (Vec<admin_types::BgHealState>, Vec<NotificationPeerErr>) {
        Default::default()
    }
    async fn get_locks(&self, ctx: &Ctx, host: &str) -> Vec<Option<PeerLocks>> {
        Vec::new()
    }
}

#[async_trait::async_trait]
impl ClusterDiagnostics for NoPeers {
    async fn netperf(&self, ctx: &Ctx, duration: Duration) -> Vec<admin_types::NetperfNodeResult> {
        Vec::new()
    }
    async fn speed_test(&self, ctx: &Ctx, sopts: SpeedTestOpts) -> Vec<SpeedTestResult> {
        Vec::new()
    }
    async fn drive_speed_test(&self, ctx: &Ctx, options: admin_types::DriveSpeedTestOpts) -> mpsc::Receiver<admin_types::DriveSpeedTestResult> {
        mpsc::channel(1).1
    }
}

impl PeerDirectory for NoPeers {
    fn peer_clients(&self) -> &[Arc<PeerRESTClient>] {
        &[]
    }
    fn rest_client_from_hash(&self, text: &str) -> Option<Arc<PeerRESTClient>> {
        None
    }
    fn get_peer_online_count(&self) -> (i32, i32) {
        Default::default()
    }
}
