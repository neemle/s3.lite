//! The notification hub with two answers a test decides: what the peers report as their site replication metrics, and the
//! errors they give when told to reload the site replication configuration. Every other call is answered as a cluster
//! without peers answers it.
use crate::admin_types;
use crate::internal::bucket::bandwidth;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tokio::sync::mpsc;

#[derive(Default)]
pub(crate) struct ScriptedPeers {
    /// The (replica count, replica size) every peer answers when asked for its site metrics.
    pub(crate) metrics: parking_lot::Mutex<Vec<(i64, i64)>>,
    /// The errors the peers give when told to reload the configuration, in the order they are listed.
    pub(crate) reload_errors: parking_lot::Mutex<Vec<String>>,
    /// How many times the peers were told to reload the configuration.
    pub(crate) reloads: AtomicUsize,
}

s3lite_service_core::impl_hub_any!(ScriptedPeers);

#[async_trait::async_trait]
impl IamPeerBroadcast for ScriptedPeers {
    async fn delete_policy(&self, _ctx: &Ctx, _policy_name: &str) -> Vec<NotificationPeerErr> {
        Vec::new()
    }
    async fn load_policy(&self, _ctx: &Ctx, _policy_name: &str) -> Vec<NotificationPeerErr> {
        Vec::new()
    }
    async fn load_policy_mapping(&self, _ctx: &Ctx, _user_or_group: &str, _user_type: IAMUserType, _is_group: bool) -> Vec<NotificationPeerErr> {
        Vec::new()
    }
    async fn delete_user(&self, _ctx: &Ctx, _access_key: &str) -> Vec<NotificationPeerErr> {
        Vec::new()
    }
    async fn load_user_by_access_key(&self, _ctx: &Ctx, _access_key: &str, _temp: bool) -> Vec<NotificationPeerErr> {
        Vec::new()
    }
}

#[async_trait::async_trait]
impl IamAccountPeerBroadcast for ScriptedPeers {
    async fn load_group(&self, _ctx: &Ctx, _group: &str) -> Vec<NotificationPeerErr> {
        Vec::new()
    }
    async fn delete_service_account(&self, _ctx: &Ctx, _access_key: &str) -> Vec<NotificationPeerErr> {
        Vec::new()
    }
    async fn load_service_account(&self, _ctx: &Ctx, _access_key: &str) -> Vec<NotificationPeerErr> {
        Vec::new()
    }
}

#[async_trait::async_trait]
impl BucketMetadataBroadcast for ScriptedPeers {
    async fn load_bucket_metadata(&self, _ctx: &Ctx, _bucket_name: &str) {}
    async fn delete_bucket_metadata(&self, _ctx: &Ctx, _bucket_name: &str) {}
    async fn load_transition_tier_config(&self, _ctx: &Ctx) {}
    async fn delete_upload_id(&self, _ctx: &Ctx, _upload_id: &str) {}
}

#[async_trait::async_trait]
impl PoolTopologyBroadcast for ScriptedPeers {
    async fn reload_pool_meta(&self, _ctx: &Ctx) {}
    async fn stop_rebalance(&self, _ctx: &Ctx) {}
    async fn load_rebalance_meta(&self, _ctx: &Ctx, _start_rebalance: bool) {}
}

#[async_trait::async_trait]
impl ServiceControlBroadcast for ScriptedPeers {
    async fn signal_config_reload(&self, _sub_sys: &str) -> Vec<NotificationPeerErr> {
        Vec::new()
    }
    async fn signal_service_v2(&self, _signal: ServiceSignal, _dry_run: bool, _exec_at: Option<Timestamp>) -> Vec<NotificationPeerErr> {
        Vec::new()
    }
    async fn service_freeze(&self, _ctx: &Ctx, _freeze: bool) -> Vec<NotificationPeerErr> {
        Vec::new()
    }
    async fn reload_site_replication_config(&self, _ctx: &Ctx) -> Vec<Option<anyhow::Error>> {
        self.reloads.fetch_add(1, Ordering::SeqCst);
        self.reload_errors.lock().iter().map(|message| Some(anyhow::anyhow!(message.clone()))).collect()
    }
}

#[async_trait::async_trait]
impl ClusterUsageReports for ScriptedPeers {
    async fn get_cluster_all_bucket_stats(&self, _ctx: &Ctx) -> Vec<BucketStatsMap> {
        Vec::new()
    }
    async fn get_cluster_bucket_stats(&self, _ctx: &Ctx, _bucket_name: &str) -> Vec<BucketStats> {
        Vec::new()
    }
    async fn get_cluster_site_metrics(&self, _ctx: &Ctx) -> Vec<SRMetricsSummary> {
        self.metrics.lock().iter().map(|(replica_count, replica_size)| SRMetricsSummary { replica_count: *replica_count, replica_size: *replica_size, ..Default::default() }).collect()
    }
    async fn get_last_day_tier_stats(&self, _ctx: &Ctx) -> DailyAllTierStats {
        Default::default()
    }
    async fn get_bandwidth_reports(&self, _ctx: &Ctx, _buckets: &[String]) -> bandwidth::BucketBandwidthReport {
        Default::default()
    }
}

#[async_trait::async_trait]
impl ClusterMetricStreams for ScriptedPeers {
    async fn get_metrics(&self, _ctx: &Ctx, _metric_type: admin_types::MetricType, _options: CollectMetricsOpts) -> Vec<RealtimeMetrics> {
        Vec::new()
    }
    async fn get_resource_metrics(&self, _ctx: &Ctx) -> Option<mpsc::Receiver<MetricV2>> {
        None
    }
    async fn get_bucket_metrics(&self, _ctx: &Ctx) -> Option<mpsc::Receiver<MetricV2>> {
        None
    }
    async fn get_cluster_metrics(&self, _ctx: &Ctx) -> Option<mpsc::Receiver<MetricV2>> {
        None
    }
    async fn get_replication_mrf(&self, _ctx: &Ctx, _bucket: &str, _node: &str) -> mpsc::Receiver<admin_types::ReplicationMRF> {
        mpsc::channel(1).1
    }
}

#[async_trait::async_trait]
impl ClusterHardwareInfo for ScriptedPeers {
    async fn get_cp_us(&self, _ctx: &Ctx) -> Vec<admin_types::CPUs> {
        Vec::new()
    }
    async fn get_net_info(&self, _ctx: &Ctx) -> Vec<admin_types::NetInfo> {
        Vec::new()
    }
    async fn get_partitions(&self, _ctx: &Ctx) -> Vec<admin_types::Partitions> {
        Vec::new()
    }
    async fn get_os_info(&self, _ctx: &Ctx) -> Vec<admin_types::OSInfo> {
        Vec::new()
    }
    async fn get_mem_info(&self, _ctx: &Ctx) -> Vec<admin_types::MemInfo> {
        Vec::new()
    }
}

#[async_trait::async_trait]
impl ClusterSystemInfo for ScriptedPeers {
    async fn get_proc_info(&self, _ctx: &Ctx) -> Vec<admin_types::ProcInfo> {
        Vec::new()
    }
    async fn get_sys_config(&self, _ctx: &Ctx) -> Vec<admin_types::SysConfig> {
        Vec::new()
    }
    async fn get_sys_services(&self, _ctx: &Ctx) -> Vec<admin_types::SysServices> {
        Vec::new()
    }
    async fn get_sys_errors(&self, _ctx: &Ctx) -> Vec<admin_types::SysErrors> {
        Vec::new()
    }
    async fn server_info(&self, _ctx: &Ctx, _metrics: bool) -> Vec<admin_types::ServerProperties> {
        Vec::new()
    }
}

#[async_trait::async_trait]
impl ClusterStorageInfo for ScriptedPeers {
    async fn storage_info(&self, ctx: &Ctx, obj_layer: &dyn ObjectLayer, metrics: bool) -> StorageInfo {
        // no peers: the drives of this node are all there are
        let local = obj_layer.local_storage_info(ctx, metrics).await;
        StorageInfo { backend: obj_layer.backend_info(), disks: local.disks, ..Default::default() }
    }
    async fn background_heal_status(&self, _ctx: &Ctx) -> (Vec<admin_types::BgHealState>, Vec<NotificationPeerErr>) {
        Default::default()
    }
    async fn get_locks(&self, _ctx: &Ctx, _host: &str) -> Vec<Option<PeerLocks>> {
        Vec::new()
    }
}

#[async_trait::async_trait]
impl ClusterDiagnostics for ScriptedPeers {
    async fn netperf(&self, _ctx: &Ctx, _duration: Duration) -> Vec<admin_types::NetperfNodeResult> {
        Vec::new()
    }
    async fn speed_test(&self, _ctx: &Ctx, _sopts: SpeedTestOpts) -> Vec<SpeedTestResult> {
        Vec::new()
    }
    async fn drive_speed_test(&self, _ctx: &Ctx, _options: admin_types::DriveSpeedTestOpts) -> mpsc::Receiver<admin_types::DriveSpeedTestResult> {
        mpsc::channel(1).1
    }
}

impl PeerDirectory for ScriptedPeers {
    fn peer_clients(&self) -> &[Arc<PeerRESTClient>] {
        &[]
    }
    fn rest_client_from_hash(&self, _text: &str) -> Option<Arc<PeerRESTClient>> {
        None
    }
    fn get_peer_online_count(&self) -> (i32, i32) {
        Default::default()
    }
}
