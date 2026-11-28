use super::*;
use crate::internal::bucket::bandwidth;
use crate::{
    BucketMetadataBroadcast, ClusterDiagnostics, ClusterHardwareInfo, ClusterMetricStreams, ClusterStorageInfo,
    ClusterSystemInfo, ClusterUsageReports, CollectMetricsOpts, DailyAllTierStats, IamAccountPeerBroadcast,
    IamPeerBroadcast, MetricV2, NotificationPeerErr, PeerDirectory, PeerLocks, PoolTopologyBroadcast, RealtimeMetrics,
    SRMetricsSummary, ServiceControlBroadcast, ServiceSignal,
};
use parking_lot::Mutex;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_rpc_client::cmd::PeerRESTClient;
use s3lite_time::Timestamp;
use s3lite_types::{
    cmd::{BucketStats, BucketStatsMap, EndpointServerPools, Endpoints, PoolEndpoints, StorageInfo, new_endpoint},
    reloc::iam::IAMUserType,
};
use std::{collections::VecDeque, time::Duration};

struct SpeedTestPeerReplies {
    replies: Mutex<VecDeque<Vec<SpeedTestResult>>>,
    concurrency: Mutex<Vec<isize>>,
}

s3lite_service_core::impl_hub_any!(SpeedTestPeerReplies);

const BENCHMARK_NODE: &str = "metrics-node:9000";
const BENCHMARK_ENDPOINT: &str = "http://metrics-node:9000";

#[async_trait::async_trait]
impl IamPeerBroadcast for SpeedTestPeerReplies {
    async fn delete_policy(&self, _ctx: &Ctx, _policy_name: &str) -> Vec<NotificationPeerErr> {
        panic!("unexpected peer operation during a speed test")
    }

    async fn load_policy(&self, _ctx: &Ctx, _policy_name: &str) -> Vec<NotificationPeerErr> {
        panic!("unexpected peer operation during a speed test")
    }

    async fn load_policy_mapping(
        &self,
        _ctx: &Ctx,
        _user_or_group: &str,
        _user_type: IAMUserType,
        _is_group: bool,
    ) -> Vec<NotificationPeerErr> {
        panic!("unexpected peer operation during a speed test")
    }

    async fn delete_user(&self, _ctx: &Ctx, _access_key: &str) -> Vec<NotificationPeerErr> {
        panic!("unexpected peer operation during a speed test")
    }

    async fn load_user_by_access_key(&self, _ctx: &Ctx, _access_key: &str, _temp: bool) -> Vec<NotificationPeerErr> {
        panic!("unexpected peer operation during a speed test")
    }
}

#[async_trait::async_trait]
impl IamAccountPeerBroadcast for SpeedTestPeerReplies {
    async fn load_group(&self, _ctx: &Ctx, _group: &str) -> Vec<NotificationPeerErr> {
        panic!("unexpected peer operation during a speed test")
    }

    async fn delete_service_account(&self, _ctx: &Ctx, _access_key: &str) -> Vec<NotificationPeerErr> {
        panic!("unexpected peer operation during a speed test")
    }

    async fn load_service_account(&self, _ctx: &Ctx, _access_key: &str) -> Vec<NotificationPeerErr> {
        panic!("unexpected peer operation during a speed test")
    }
}

#[async_trait::async_trait]
impl BucketMetadataBroadcast for SpeedTestPeerReplies {
    async fn load_bucket_metadata(&self, _ctx: &Ctx, _bucket_name: &str) {
        panic!("unexpected peer operation during a speed test")
    }

    async fn delete_bucket_metadata(&self, _ctx: &Ctx, _bucket_name: &str) {
        panic!("unexpected peer operation during a speed test")
    }

    async fn load_transition_tier_config(&self, _ctx: &Ctx) {
        panic!("unexpected peer operation during a speed test")
    }

    async fn delete_upload_id(&self, _ctx: &Ctx, _upload_id: &str) {
        panic!("unexpected peer operation during a speed test")
    }
}

#[async_trait::async_trait]
impl PoolTopologyBroadcast for SpeedTestPeerReplies {
    async fn reload_pool_meta(&self, _ctx: &Ctx) {
        panic!("unexpected peer operation during a speed test")
    }

    async fn stop_rebalance(&self, _ctx: &Ctx) {
        panic!("unexpected peer operation during a speed test")
    }

    async fn load_rebalance_meta(&self, _ctx: &Ctx, _start_rebalance: bool) {
        panic!("unexpected peer operation during a speed test")
    }
}

#[async_trait::async_trait]
impl ServiceControlBroadcast for SpeedTestPeerReplies {
    async fn signal_config_reload(&self, _sub_sys: &str) -> Vec<NotificationPeerErr> {
        panic!("unexpected peer operation during a speed test")
    }

    async fn signal_service_v2(
        &self,
        _signal: ServiceSignal,
        _dry_run: bool,
        _exec_at: Option<Timestamp>,
    ) -> Vec<NotificationPeerErr> {
        panic!("unexpected peer operation during a speed test")
    }

    async fn service_freeze(&self, _ctx: &Ctx, _freeze: bool) -> Vec<NotificationPeerErr> {
        panic!("unexpected peer operation during a speed test")
    }

    async fn reload_site_replication_config(&self, _ctx: &Ctx) -> Vec<Option<anyhow::Error>> {
        panic!("unexpected peer operation during a speed test")
    }
}

#[async_trait::async_trait]
impl ClusterUsageReports for SpeedTestPeerReplies {
    async fn get_cluster_all_bucket_stats(&self, _ctx: &Ctx) -> Vec<BucketStatsMap> {
        panic!("unexpected peer operation during a speed test")
    }

    async fn get_cluster_bucket_stats(&self, _ctx: &Ctx, _bucket_name: &str) -> Vec<BucketStats> {
        panic!("unexpected peer operation during a speed test")
    }

    async fn get_cluster_site_metrics(&self, _ctx: &Ctx) -> Vec<SRMetricsSummary> {
        panic!("unexpected peer operation during a speed test")
    }

    async fn get_last_day_tier_stats(&self, _ctx: &Ctx) -> DailyAllTierStats {
        panic!("unexpected peer operation during a speed test")
    }

    async fn get_bandwidth_reports(&self, _ctx: &Ctx, _buckets: &[String]) -> bandwidth::BucketBandwidthReport {
        panic!("unexpected peer operation during a speed test")
    }
}

#[async_trait::async_trait]
impl ClusterMetricStreams for SpeedTestPeerReplies {
    async fn get_metrics(
        &self,
        _ctx: &Ctx,
        _metric_type: admin_types::MetricType,
        _options: CollectMetricsOpts,
    ) -> Vec<RealtimeMetrics> {
        panic!("unexpected peer operation during a speed test")
    }

    async fn get_resource_metrics(&self, _ctx: &Ctx) -> Option<mpsc::Receiver<MetricV2>> {
        panic!("unexpected peer operation during a speed test")
    }

    async fn get_bucket_metrics(&self, _ctx: &Ctx) -> Option<mpsc::Receiver<MetricV2>> {
        panic!("unexpected peer operation during a speed test")
    }

    async fn get_cluster_metrics(&self, _ctx: &Ctx) -> Option<mpsc::Receiver<MetricV2>> {
        panic!("unexpected peer operation during a speed test")
    }

    async fn get_replication_mrf(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _node: &str,
    ) -> mpsc::Receiver<admin_types::ReplicationMRF> {
        panic!("unexpected peer operation during a speed test")
    }
}

#[async_trait::async_trait]
impl ClusterHardwareInfo for SpeedTestPeerReplies {
    async fn get_cp_us(&self, _ctx: &Ctx) -> Vec<admin_types::CPUs> {
        panic!("unexpected peer operation during a speed test")
    }

    async fn get_net_info(&self, _ctx: &Ctx) -> Vec<admin_types::NetInfo> {
        panic!("unexpected peer operation during a speed test")
    }

    async fn get_partitions(&self, _ctx: &Ctx) -> Vec<admin_types::Partitions> {
        panic!("unexpected peer operation during a speed test")
    }

    async fn get_os_info(&self, _ctx: &Ctx) -> Vec<admin_types::OSInfo> {
        panic!("unexpected peer operation during a speed test")
    }

    async fn get_mem_info(&self, _ctx: &Ctx) -> Vec<admin_types::MemInfo> {
        panic!("unexpected peer operation during a speed test")
    }
}

#[async_trait::async_trait]
impl ClusterSystemInfo for SpeedTestPeerReplies {
    async fn get_proc_info(&self, _ctx: &Ctx) -> Vec<admin_types::ProcInfo> {
        panic!("unexpected peer operation during a speed test")
    }

    async fn get_sys_config(&self, _ctx: &Ctx) -> Vec<admin_types::SysConfig> {
        panic!("unexpected peer operation during a speed test")
    }

    async fn get_sys_services(&self, _ctx: &Ctx) -> Vec<admin_types::SysServices> {
        panic!("unexpected peer operation during a speed test")
    }

    async fn get_sys_errors(&self, _ctx: &Ctx) -> Vec<admin_types::SysErrors> {
        panic!("unexpected peer operation during a speed test")
    }

    async fn server_info(&self, _ctx: &Ctx, _metrics: bool) -> Vec<admin_types::ServerProperties> {
        panic!("unexpected peer operation during a speed test")
    }
}

#[async_trait::async_trait]
impl ClusterStorageInfo for SpeedTestPeerReplies {
    async fn storage_info(&self, _ctx: &Ctx, _obj_layer: &dyn ObjectLayer, _metrics: bool) -> StorageInfo {
        panic!("unexpected peer operation during a speed test")
    }

    async fn background_heal_status(&self, _ctx: &Ctx) -> (Vec<admin_types::BgHealState>, Vec<NotificationPeerErr>) {
        panic!("unexpected peer operation during a speed test")
    }

    async fn get_locks(&self, _ctx: &Ctx, _host: &str) -> Vec<Option<PeerLocks>> {
        panic!("unexpected peer operation during a speed test")
    }
}

#[async_trait::async_trait]
impl ClusterDiagnostics for SpeedTestPeerReplies {
    async fn netperf(&self, _ctx: &Ctx, _duration: Duration) -> Vec<admin_types::NetperfNodeResult> {
        panic!("unexpected peer operation during a speed test")
    }

    async fn speed_test(&self, _: &Ctx, options: SpeedTestOpts) -> Vec<SpeedTestResult> {
        assert_eq!(options.bucket_name, "speedtest");
        assert_eq!(options.object_size, 1024);
        self.concurrency.lock().push(options.concurrency);
        self.replies.lock().pop_front().expect("unexpected speed-test round")
    }

    async fn drive_speed_test(
        &self,
        _ctx: &Ctx,
        _options: admin_types::DriveSpeedTestOpts,
    ) -> mpsc::Receiver<admin_types::DriveSpeedTestResult> {
        panic!("unexpected peer operation during a speed test")
    }
}

impl PeerDirectory for SpeedTestPeerReplies {
    fn peer_clients(&self) -> &[Arc<PeerRESTClient>] {
        &[]
    }

    fn rest_client_from_hash(&self, _text: &str) -> Option<Arc<PeerRESTClient>> {
        panic!("unexpected peer operation during a speed test")
    }

    fn get_peer_online_count(&self) -> (i32, i32) {
        panic!("unexpected peer operation during a speed test")
    }
}

fn app_with_eight_drives() -> &'static AppState {
    let app = Box::leak(Box::new(AppState::new()));
    *app.cells.rt.local_node_name.write() = BENCHMARK_NODE.into();
    let endpoints = (0..8)
        .map(|index| new_endpoint(&format!("/data/drive-{index}")).unwrap())
        .collect();
    *app.cells.rt.endpoints.write() = EndpointServerPools(vec![PoolEndpoints {
        set_count: 1,
        drives_per_set: 8,
        endpoints: Endpoints(endpoints),
        ..Default::default()
    }]);
    app
}

async fn autotuned_reports(rounds: Vec<Vec<SpeedTestResult>>) -> (Vec<admin_types::SpeedTestResult>, Vec<isize>) {
    let app = app_with_eight_drives();
    let peers = Arc::new(SpeedTestPeerReplies {
        replies: Mutex::new(rounds.into()),
        concurrency: Mutex::new(Vec::new()),
    });
    app.notify.notification_sys.svc_set(Some(peers.clone()));
    let options = SpeedTestOpts {
        concurrency_start: 32,
        object_size: 1024,
        duration: Duration::from_secs(2),
        bucket_name: "speedtest".into(),
        autotune: true,
        ..Default::default()
    };
    let mut receiver = object_speed_test(app, &Ctx::background(), options);
    let mut reports = Vec::new();
    while let Some(report) = receiver.recv().await {
        reports.push(report);
    }
    assert!(peers.replies.lock().is_empty());
    let concurrency = peers.concurrency.lock().clone();
    (reports, concurrency)
}

fn transfers(downloads: u64, uploads: u64) -> SpeedTestResult {
    SpeedTestResult {
        endpoint: BENCHMARK_ENDPOINT.into(),
        downloads,
        uploads,
        ..Default::default()
    }
}

#[tokio::test]
async fn autotune_stops_at_the_read_throughput_peak() {
    let (reports, concurrency) = autotuned_reports(vec![
        vec![transfers(6144, 3072)],
        vec![transfers(6144, 4096)],
    ])
    .await;

    let start = std::thread::available_parallelism()
        .map_or(1, |cpus| cpus.get() as isize)
        .min(8);
    assert_eq!(concurrency, [start, start + (start + 1) / 2]);
    assert_eq!(reports.len(), 2);
    assert_eq!(reports[0].disks, 8);
    assert_eq!(reports[1].get_stats.throughput_per_sec, 3072);
    assert_eq!(reports[1].put_stats.throughput_per_sec, 2048);
    assert_eq!(reports[1].servers, 1);
    assert_eq!(reports[1].get_stats.servers[0].endpoint, BENCHMARK_ENDPOINT);
}

#[tokio::test]
async fn autotune_reports_faster_writes_even_if_reads_slow_down() {
    let (reports, _) = autotuned_reports(vec![
        vec![transfers(4096, 2048)],
        vec![transfers(2048, 8192)],
    ])
    .await;

    assert_eq!(reports.len(), 2);
    assert_eq!(reports[1].get_stats.throughput_per_sec, 1024);
    assert_eq!(reports[1].put_stats.throughput_per_sec, 4096);
}

#[tokio::test]
async fn autotune_stops_and_reports_a_node_failure() {
    let mut failure = transfers(1024, 1024);
    failure.error = "disk unavailable".into();
    let (reports, _) = autotuned_reports(vec![vec![failure]]).await;
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].get_stats.servers[0].err, "disk unavailable");
}
