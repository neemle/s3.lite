use super::*;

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
