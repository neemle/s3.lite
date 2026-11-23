//! PORT OF go-src/cmd/metrics-realtime.go (233 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::metrics;
use s3lite_grid::internal::grid;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_ports::hubs::iam::notify;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_service_core::cmd::{BucketMetadataRegistry, api, cfg, host, infra, rt, types};
use s3lite_service_core::cmd::batch_types::BatchMetricsView;
use s3lite_service_core::cmd::hub_ports::{ClusterHardwareInfo, ClusterMetricStreams, HostPorts, drive};
use s3lite_service_core::cmd::peer_rest_client::PeerRESTClientRoot;
use s3lite_xl_storage::host::XlStorageHost;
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
use crate::cmd::AppState;
use crate::cmd::CollectMetricsOpts;
use std::collections::HashMap;
use std::collections::HashSet;
use crate::cmd::RealtimeMetrics;
use anyhow::Result;
use crate::cmd::get_local_server_property;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_time::Timestamp;
use s3lite_admin_types as admin_types;
use s3lite_sysio::disk;
use s3lite_kernel::internal::net;
use s3lite_ctx::Ctx;
use crate::cmd::host_stats;


//// The name this node reports its metrics under; none when the hosts asked for do not include this node.
async fn reporting_host_name(app: &AppState, options: &CollectMetricsOpts) -> Option<String> {
    let host = app.host_ports();
    let mut host_name = host.node.srv_addr();
    if !options.hosts.is_empty() {
        let endpoints = host.node.endpoints();
        let local_node_name = host.node.local_node_name();
        let server = get_local_server_property(app, endpoints, Some(&local_node_name), false).await;
        if !options.hosts.contains(&server.endpoint) {
            return None;
        }
        host_name = server.endpoint;
    }

    if host_name.starts_with(":") && !host.node.local_node_name().starts_with(":") {
        host_name = host.node.local_node_name();
    }
    Some(host_name)
}

/// Collects the realtime metrics of this node, one type after the other, into one report.
struct LocalCollector<'a> {
    app: &'a AppState,
    options: &'a CollectMetricsOpts,
    host_name: String,
    report: RealtimeMetrics,
}

impl LocalCollector<'_> {
    async fn collect_disk(&mut self) {
        self.report.realtime_metrics.by_disk = HashMap::new();
        let mut aggregate = admin_types::DiskMetric {
            collected_at: Timestamp::now(),
            ..Default::default()
        };
        for (name, disk) in collect_local_disks_metrics(&self.app.infra, &self.options.disks).await {
            self.report.realtime_metrics.by_disk.insert(name, disk.clone());
            aggregate.merge(&disk);
        }
        self.report.aggregated.metrics.disk = Some(aggregate);
    }

    fn collect_net(&mut self) {
        let mut net_metrics = admin_types::NetMetrics {
            collected_at: utc_now(),
            interface_name: self.app.infra.internode_interface.read().clone(),
            ..Default::default()
        };
        match net::get_interface_net_stats(&self.app.infra.internode_interface.read()) {
            Err(error) => self.report.realtime_metrics.errors.push(format!("{}: {}  (nicstats)", self.host_name, error)),
            Ok(net_stats) => net_metrics.net_stats = net_stats,
        }
        self.report.aggregated.metrics.net = Some(net_metrics);
    }

    fn collect_cpu(&mut self) {
        self.record_cpu(host_stats::cpu_times());
    }

    /// The CPU metrics of the host given the CPU times it reported (or why it could not).
    fn record_cpu(&mut self, times: Result<admin_types::TimesStat>) {
        let mut cpu_metrics = admin_types::CPUMetrics {
            collected_at: utc_now(),
            ..Default::default()
        };
        match times {
            Err(error) => self.report.realtime_metrics.errors.push(format!("{}: {} (cpuTimes)", self.host_name, error)),
            // not collecting per-cpu stats: the total of all CPUs
            Ok(times) => cpu_metrics.times_stat = Some(times),
        }
        cpu_metrics.cpu_count = host_stats::logical_cpus() as i32;
        cpu_metrics.load_stat = Some(host_stats::load_average());
        self.report.aggregated.metrics.cpu = Some(cpu_metrics);
    }

    async fn collect_mem(&mut self) {
        let info = admin_types::get_mem_info(&GLOBAL_CONTEXT, &self.host_name).await;
        self.report.aggregated.metrics.mem = Some(admin_types::MemMetrics { collected_at: utc_now(), info, ..Default::default() });
    }

    fn collect_rpc(&mut self) {
        self.record_rpc(self.app.infra.grid.load().as_ref().map(|grid| grid.conn_stats()));
    }

    /// The RPC metrics of the host given the connection statistics of its grid (none while there is no grid).
    fn record_rpc(&mut self, grid_stats: Option<admin_types::RPCMetrics>) {
        match grid_stats {
            None => self.report.realtime_metrics.errors.push(format!("{}: Grid not initialized", self.host_name)),
            Some(stats) => self.report.aggregated.metrics.rpc = Some(stats),
        }
    }

    /// The metrics that are read from the state of the server.
    fn collect_state(&mut self, types: admin_types::MetricType) {
        let app = self.app;
        if types.includes(admin_types::METRICS_SCANNER) {
            self.report.aggregated.metrics.scanner = Some(app.scanner.scanner_metrics.report(app.host_ports()));
        }
        if types.includes(admin_types::METRICS_OS) {
            self.report.aggregated.metrics.os = Some(app.tele.os_metrics.report());
        }
        if types.includes(admin_types::METRICS_BATCH_JOBS) {
            self.report.aggregated.batch_jobs = app.batch.batch_jobs_metrics.as_ref().map(|metrics| metrics.report(&self.options.job_id));
        }
        if types.includes(admin_types::METRICS_SITE_RESYNC) {
            self.report.aggregated.metrics.site_resync = app.repl.site_resync_metrics.report(&self.options.dep_id);
        }
    }

    /// The metrics that are read from the host.
    async fn collect_host(&mut self, types: admin_types::MetricType) {
        if types.includes(admin_types::METRIC_NET) {
            self.collect_net();
        }
        if types.includes(admin_types::METRICS_MEM) {
            self.collect_mem().await;
        }
        if types.includes(admin_types::METRICS_CPU) {
            self.collect_cpu();
        }
        if types.includes(admin_types::METRICS_RPC) {
            self.collect_rpc();
        }
    }

    async fn collect(&mut self, types: admin_types::MetricType) {
        if types.includes(admin_types::METRICS_DISK) {
            self.collect_disk().await;
        }
        self.collect_state(types);
        self.collect_host(types).await;
        // Add types...
    }
}

// TODO(port): async because getLocalServerProperty is async in the Rust port.
pub async fn collect_local_metrics(app: &AppState, types: admin_types::MetricType, options: &CollectMetricsOpts) -> RealtimeMetrics {
    if types == admin_types::METRICS_NONE {
        return RealtimeMetrics::default();
    }
    let Some(host_name) = reporting_host_name(app, options).await else {
        return RealtimeMetrics::default();
    };

    let mut collector = LocalCollector { app, options, host_name, report: RealtimeMetrics::default() };
    collector.collect(types).await;
    let LocalCollector { host_name, mut report, .. } = collector;

    // ByHost is a shallow reference, so careful about sharing.
    report.by_host = HashMap::from([(host_name.clone(), report.aggregated.clone())]);
    report.realtime_metrics.hosts.push(host_name);
    report
}

/// The I/O counters of a drive; none when they cannot be read.
fn drive_io_stats(drive: &admin_types::Disk) -> Option<admin_types::DiskIOStats> {
    // The call can fail: a drive that is not a device of its own (a tmpfs, a network mount) has no counters.
    disk::get_drive_stats(drive.major, drive.minor).ok().map(|stats| io_stats_of(&stats))
}

/// The I/O counters the kernel keeps of a device, as the admin API reports them.
fn io_stats_of(stats: &disk::IOStats) -> admin_types::DiskIOStats {
    admin_types::DiskIOStats {
        read_i_os: stats.read_i_os,
        read_merges: stats.read_merges,
        read_sectors: stats.read_sectors,
        read_ticks: stats.read_ticks,
        write_i_os: stats.write_i_os,
        write_merges: stats.write_merges,
        write_sectors: stats.write_sectors,
        write_ticks: stats.write_ticks,
        current_i_os: stats.current_i_os,
        total_ticks: stats.total_ticks,
        req_ticks: stats.req_ticks,
        discard_i_os: stats.discard_i_os,
        discard_merges: stats.discard_merges,
        discard_sectors: stats.discard_sectors,
        discard_ticks: stats.discard_ticks,
        flush_i_os: stats.flush_i_os,
        flush_ticks: stats.flush_ticks,
        ..Default::default()
    }
}

/// The metric of an online drive: its operation counts and its I/O counters (when it has any).
fn online_drive_metric(drive: &admin_types::Disk, io_stats: Option<admin_types::DiskIOStats>) -> admin_types::DiskMetric {
    let mut metric = admin_types::DiskMetric { n_disks: 1, healing: if drive.healing { 1 } else { 0 }, ..Default::default() };
    if let Some(drive_metrics) = &drive.metrics {
        metric.life_time_ops = drive_metrics.api_calls.iter().filter(|(_, calls)| **calls != 0).map(|(api, calls)| (api.clone(), *calls)).collect();
        metric.last_minute.operations = drive_metrics.last_minute.iter().filter(|(_, latency)| latency.count != 0).map(|(api, latency)| (api.clone(), latency.clone())).collect();
    }
    metric.io_stats = io_stats.unwrap_or_default();
    metric
}

pub async fn collect_local_disks_metrics(infra: &InfraState, disks: &HashSet<String>) -> HashMap<String, admin_types::DiskMetric> {
    let Some(obj_layer) = infra.object_layer() else { return HashMap::new() };

    let storage_info = obj_layer.local_storage_info(&GLOBAL_CONTEXT, true).await;
    let mut metrics: HashMap<String, admin_types::DiskMetric> = HashMap::new();
    for drive in storage_info.disks.iter().filter(|drive| disks.is_empty() || disks.contains(&drive.endpoint)) {
        let online = drive.state == admin_types::DRIVE_STATE_OK || drive.state == admin_types::DRIVE_STATE_UNFORMATTED;
        let metric = if online { online_drive_metric(drive, drive_io_stats(drive)) } else { admin_types::DiskMetric { n_disks: 1, offline: 1, ..Default::default() } };
        metrics.insert(drive.endpoint.clone(), metric);
    }
    metrics
}

pub async fn collect_remote_metrics(notify: &NotifyState, rt: HostPorts<'_>, ctx: &Ctx, types: admin_types::MetricType, options: &CollectMetricsOpts) -> RealtimeMetrics {
    if !rt.node.is_dist_erasure() {
        return RealtimeMetrics::default();
    }
    let all = notify.notification_sys.get_metrics(ctx, types, options.clone()).await;
    merge_reports(&all)
}

/// The reports of the peers as one.
fn merge_reports(reports: &[RealtimeMetrics]) -> RealtimeMetrics {
    let mut merged = RealtimeMetrics::default();
    reports.iter().for_each(|report| merged.merge(Some(report)));
    merged
}

#[cfg(test)]
mod tests;
