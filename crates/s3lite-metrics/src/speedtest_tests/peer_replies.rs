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

#[path = "peer_replies/broadcast_replies.rs"]
mod broadcast_replies;
#[path = "peer_replies/cluster_replies.rs"]
mod cluster_replies;
use broadcast_replies::*;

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
