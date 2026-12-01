//! The cluster notification hub as the entry point of a batch job sees it: starting a job only asks whether the hub is
//! installed at all, so any call of this double is a bug in the test that made it.
#![warn(unused_must_use)]

use s3lite_ctx::Ctx;
use s3lite_service_core::admin_types;
use s3lite_service_core::cmd::*;
use s3lite_service_core::internal::bucket::bandwidth;
use s3lite_service_core::prelude::*;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_rpc_client::cmd::PeerRESTClient;
use s3lite_time::Timestamp;
use s3lite_types::cmd::*;
use s3lite_types::reloc::iam::IAMUserType;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

#[derive(Default)]
pub(crate) struct TestNotify;

s3lite_service_core::impl_hub_any!(TestNotify);

impl TestNotify {
    fn unused(&self) -> ! {
        panic!("a batch job request reached the notification hub: only its presence is checked there");
    }
}

impl PeerDirectory for TestNotify {
    fn peer_clients(&self) -> &[Arc<PeerRESTClient>] {
        self.unused()
    }

    fn rest_client_from_hash(&self, _text: &str) -> Option<Arc<PeerRESTClient>> {
        self.unused()
    }

    fn get_peer_online_count(&self) -> (i32, i32) {
        self.unused()
    }
}

#[async_trait::async_trait]
impl IamPeerBroadcast for TestNotify {
    async fn delete_policy(&self, _ctx: &Ctx, _policy_name: &str) -> Vec<NotificationPeerErr> {
        self.unused()
    }

    async fn load_policy(&self, _ctx: &Ctx, _policy_name: &str) -> Vec<NotificationPeerErr> {
        self.unused()
    }

    async fn load_policy_mapping(&self, _ctx: &Ctx, _user_or_group: &str, _user_type: IAMUserType, _is_group: bool) -> Vec<NotificationPeerErr> {
        self.unused()
    }

    async fn delete_user(&self, _ctx: &Ctx, _access_key: &str) -> Vec<NotificationPeerErr> {
        self.unused()
    }

    async fn load_user_by_access_key(&self, _ctx: &Ctx, _access_key: &str, _temp: bool) -> Vec<NotificationPeerErr> {
        self.unused()
    }
}

#[async_trait::async_trait]
impl IamAccountPeerBroadcast for TestNotify {
    async fn load_group(&self, _ctx: &Ctx, _group: &str) -> Vec<NotificationPeerErr> {
        self.unused()
    }

    async fn delete_service_account(&self, _ctx: &Ctx, _access_key: &str) -> Vec<NotificationPeerErr> {
        self.unused()
    }

    async fn load_service_account(&self, _ctx: &Ctx, _access_key: &str) -> Vec<NotificationPeerErr> {
        self.unused()
    }
}

#[async_trait::async_trait]
impl BucketMetadataBroadcast for TestNotify {
    async fn load_bucket_metadata(&self, _ctx: &Ctx, _bucket_name: &str) {
        self.unused()
    }

    async fn delete_bucket_metadata(&self, _ctx: &Ctx, _bucket_name: &str) {
        self.unused()
    }

    async fn load_transition_tier_config(&self, _ctx: &Ctx) {
        self.unused()
    }

    async fn delete_upload_id(&self, _ctx: &Ctx, _upload_id: &str) {
        self.unused()
    }
}

#[async_trait::async_trait]
impl PoolTopologyBroadcast for TestNotify {
    async fn reload_pool_meta(&self, _ctx: &Ctx) {
        self.unused()
    }

    async fn stop_rebalance(&self, _ctx: &Ctx) {
        self.unused()
    }

    async fn load_rebalance_meta(&self, _ctx: &Ctx, _start_rebalance: bool) {
        self.unused()
    }
}

#[async_trait::async_trait]
impl ServiceControlBroadcast for TestNotify {
    async fn signal_config_reload(&self, _sub_sys: &str) -> Vec<NotificationPeerErr> {
        self.unused()
    }

    async fn signal_service_v2(&self, _signal: ServiceSignal, _dry_run: bool, _exec_at: Option<Timestamp>) -> Vec<NotificationPeerErr> {
        self.unused()
    }

    async fn service_freeze(&self, _ctx: &Ctx, _freeze: bool) -> Vec<NotificationPeerErr> {
        self.unused()
    }

    async fn reload_site_replication_config(&self, _ctx: &Ctx) -> Vec<Option<Error>> {
        self.unused()
    }
}

#[async_trait::async_trait]
impl ClusterUsageReports for TestNotify {
    async fn get_cluster_all_bucket_stats(&self, _ctx: &Ctx) -> Vec<BucketStatsMap> {
        self.unused()
    }

    async fn get_cluster_bucket_stats(&self, _ctx: &Ctx, _bucket_name: &str) -> Vec<BucketStats> {
        self.unused()
    }

    async fn get_cluster_site_metrics(&self, _ctx: &Ctx) -> Vec<SRMetricsSummary> {
        self.unused()
    }

    async fn get_last_day_tier_stats(&self, _ctx: &Ctx) -> DailyAllTierStats {
        self.unused()
    }

    async fn get_bandwidth_reports(&self, _ctx: &Ctx, _buckets: &[String]) -> bandwidth::BucketBandwidthReport {
        self.unused()
    }
}

#[async_trait::async_trait]
impl ClusterMetricStreams for TestNotify {
    async fn get_metrics(&self, _ctx: &Ctx, _metric_type: admin_types::MetricType, _options: CollectMetricsOpts) -> Vec<RealtimeMetrics> {
        self.unused()
    }

    async fn get_resource_metrics(&self, _ctx: &Ctx) -> Option<mpsc::Receiver<MetricV2>> {
        self.unused()
    }

    async fn get_bucket_metrics(&self, _ctx: &Ctx) -> Option<mpsc::Receiver<MetricV2>> {
        self.unused()
    }

    async fn get_cluster_metrics(&self, _ctx: &Ctx) -> Option<mpsc::Receiver<MetricV2>> {
        self.unused()
    }

    async fn get_replication_mrf(&self, _ctx: &Ctx, _bucket: &str, _node: &str) -> mpsc::Receiver<admin_types::ReplicationMRF> {
        self.unused()
    }
}

#[async_trait::async_trait]
impl ClusterHardwareInfo for TestNotify {
    async fn get_cp_us(&self, _ctx: &Ctx) -> Vec<admin_types::CPUs> {
        self.unused()
    }

    async fn get_net_info(&self, _ctx: &Ctx) -> Vec<admin_types::NetInfo> {
        self.unused()
    }

    async fn get_partitions(&self, _ctx: &Ctx) -> Vec<admin_types::Partitions> {
        self.unused()
    }

    async fn get_os_info(&self, _ctx: &Ctx) -> Vec<admin_types::OSInfo> {
        self.unused()
    }

    async fn get_mem_info(&self, _ctx: &Ctx) -> Vec<admin_types::MemInfo> {
        self.unused()
    }
}

#[async_trait::async_trait]
impl ClusterSystemInfo for TestNotify {
    async fn get_proc_info(&self, _ctx: &Ctx) -> Vec<admin_types::ProcInfo> {
        self.unused()
    }

    async fn get_sys_config(&self, _ctx: &Ctx) -> Vec<admin_types::SysConfig> {
        self.unused()
    }

    async fn get_sys_services(&self, _ctx: &Ctx) -> Vec<admin_types::SysServices> {
        self.unused()
    }

    async fn get_sys_errors(&self, _ctx: &Ctx) -> Vec<admin_types::SysErrors> {
        self.unused()
    }

    async fn server_info(&self, _ctx: &Ctx, _metrics: bool) -> Vec<admin_types::ServerProperties> {
        self.unused()
    }
}

#[async_trait::async_trait]
impl ClusterStorageInfo for TestNotify {
    async fn storage_info(&self, _ctx: &Ctx, _obj_layer: &dyn ObjectLayer, _metrics: bool) -> admin_types::StorageInfo {
        self.unused()
    }

    async fn background_heal_status(&self, _ctx: &Ctx) -> (Vec<admin_types::BgHealState>, Vec<NotificationPeerErr>) {
        self.unused()
    }

    async fn get_locks(&self, _ctx: &Ctx, _host: &str) -> Vec<Option<PeerLocks>> {
        self.unused()
    }
}

#[async_trait::async_trait]
impl ClusterDiagnostics for TestNotify {
    async fn netperf(&self, _ctx: &Ctx, _duration: Duration) -> Vec<admin_types::NetperfNodeResult> {
        self.unused()
    }

    async fn speed_test(&self, _ctx: &Ctx, _sopts: SpeedTestOpts) -> Vec<SpeedTestResult> {
        self.unused()
    }

    async fn drive_speed_test(&self, _ctx: &Ctx, _options: admin_types::DriveSpeedTestOpts) -> mpsc::Receiver<admin_types::DriveSpeedTestResult> {
        self.unused()
    }
}
