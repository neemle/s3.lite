use crate::metrics;
use s3lite_kernel::domain::kernel::net;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_service_core::cmd::{BucketMetadataRefresh, BucketMetadataRegistry, cfg, tele, types};
use s3lite_service_core::cmd::hub_ports::drive;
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
use crate::cmd::CPU_IDLE;
use crate::cmd::CPU_IO_WAIT;
use crate::cmd::CPU_SUBSYSTEM;
use crate::cmd::CollectMetricsOpts;
use crate::cmd::DRIVE_SUBSYSTEM;
use s3lite_types::cmd::DiskInfoOptions;
use std::time::Duration;
use std::collections::HashMap;
use crate::cmd::INTERFACE_SUBSYSTEM;
use crate::cmd::KIB;
use crate::cmd::MEM_AVAILABLE;
use crate::cmd::MEM_BUFFERS;
use crate::cmd::MEM_CACHE;
use crate::cmd::MEM_FREE;
use crate::cmd::MEM_SHARED;
use crate::cmd::MEM_SUBSYSTEM;
use crate::cmd::MEM_USED;
use crate::cmd::MEM_USED_PERC;
use crate::cmd::MetricName;
use crate::cmd::MetricSubsystem;
use crate::cmd::RealtimeMetrics;
use crate::cmd::ResourceMetric;
use crate::cmd::ResourceMetrics;
use crate::cmd::SECTOR_SIZE;
use std::time::SystemTime;
use crate::cmd::TOTAL_BYTES;
use crate::cmd::TOTAL_METRIC;
use crate::cmd::USED_BYTES;
use crate::cmd::collect_local_metrics;
use crate::cmd::get_diff_stats;
use crate::cmd::get_resource_key;
use crate::cmd::get_resource_metrics;
use crate::cmd::new_srv_resource_collector;
use s3lite_ctx::Ctx;
use std::borrow::Cow;
use s3lite_admin_types as admin_types;

 // github.com/prometheus/client_golang/prometheus

pub const RESOURCE_METRICS_COLLECTION_INTERVAL: Duration = Duration::from_secs(60);

// drive stats
pub const TOTAL_INODES: MetricName = Cow::Borrowed("total_inodes");
pub const READS_PER_SEC: MetricName = Cow::Borrowed("reads_per_sec");
pub const WRITES_PER_SEC: MetricName = Cow::Borrowed("writes_per_sec");
pub const READS_KB_PER_SEC: MetricName = Cow::Borrowed("reads_kb_per_sec");
pub const WRITES_KB_PER_SEC: MetricName = Cow::Borrowed("writes_kb_per_sec");
pub const READS_AWAIT: MetricName = Cow::Borrowed("reads_await");
pub const WRITES_AWAIT: MetricName = Cow::Borrowed("writes_await");
pub const PERC_UTIL: MetricName = Cow::Borrowed("perc_util");
pub const USED_INODES: MetricName = Cow::Borrowed("used_inodes");

// network stats
pub const INTERFACE_RX_BYTES: MetricName = Cow::Borrowed("rx_bytes");
pub const INTERFACE_RX_ERRORS: MetricName = Cow::Borrowed("rx_errors");
pub const INTERFACE_TX_BYTES: MetricName = Cow::Borrowed("tx_bytes");
pub const INTERFACE_TX_ERRORS: MetricName = Cow::Borrowed("tx_errors");

// cpu stats
pub const CPU_USER: MetricName = Cow::Borrowed("user");
pub const CPU_SYSTEM: MetricName = Cow::Borrowed("system");
pub const CPU_NICE: MetricName = Cow::Borrowed("nice");
pub const CPU_STEAL: MetricName = Cow::Borrowed("steal");
pub const CPU_LOAD1: MetricName = Cow::Borrowed("load1");
pub const CPU_LOAD5: MetricName = Cow::Borrowed("load5");
pub const CPU_LOAD15: MetricName = Cow::Borrowed("load15");
pub const CPU_LOAD1_PERC: MetricName = Cow::Borrowed("load1_perc");
pub const CPU_LOAD5_PERC: MetricName = Cow::Borrowed("load5_perc");
pub const CPU_LOAD15_PERC: MetricName = Cow::Borrowed("load15_perc");




/// The help of the network interface metrics.
fn interface_help(interval: &str) -> [(MetricName, String); 4] {
    [
        (INTERFACE_RX_BYTES, format!("Bytes received on the interface in {interval}")),
        (INTERFACE_RX_ERRORS, format!("Receive errors in {interval}")),
        (INTERFACE_TX_BYTES, format!("Bytes transmitted in {interval}")),
        (INTERFACE_TX_ERRORS, format!("Transmit errors in {interval}")),
    ]
}

/// The help of the memory metrics.
fn memory_help() -> [(MetricName, String); 8] {
    [
        (TOTAL_METRIC, "Total memory on the node".to_string()),
        (Cow::Borrowed(MEM_USED), "Used memory on the node".to_string()),
        (Cow::Borrowed(MEM_USED_PERC), "Used memory percentage on the node".to_string()),
        (Cow::Borrowed(MEM_FREE), "Free memory on the node".to_string()),
        (Cow::Borrowed(MEM_SHARED), "Shared memory on the node".to_string()),
        (Cow::Borrowed(MEM_BUFFERS), "Buffers memory on the node".to_string()),
        (Cow::Borrowed(MEM_CACHE), "Cache memory on the node".to_string()),
        (Cow::Borrowed(MEM_AVAILABLE), "Available memory on the node".to_string()),
    ]
}

/// The help of the drive metrics.
fn drive_help() -> [(MetricName, String); 11] {
    [
        (READS_PER_SEC, "Reads per second on a drive".to_string()),
        (WRITES_PER_SEC, "Writes per second on a drive".to_string()),
        (READS_KB_PER_SEC, "Kilobytes read per second on a drive".to_string()),
        (WRITES_KB_PER_SEC, "Kilobytes written per second on a drive".to_string()),
        (READS_AWAIT, "Average time for read requests to be served on a drive".to_string()),
        (WRITES_AWAIT, "Average time for write requests to be served on a drive".to_string()),
        (PERC_UTIL, "Percentage of time the disk was busy".to_string()),
        (USED_BYTES, "Used bytes on a drive".to_string()),
        (TOTAL_BYTES, "Total bytes on a drive".to_string()),
        (USED_INODES, "Total inodes used on a drive".to_string()),
        (TOTAL_INODES, "Total inodes on a drive".to_string()),
    ]
}

/// The help of the CPU metrics.
fn cpu_help() -> [(MetricName, String); 12] {
    [
        (CPU_USER, "CPU user time".to_string()),
        (CPU_SYSTEM, "CPU system time".to_string()),
        (CPU_IDLE, "CPU idle time".to_string()),
        (CPU_IO_WAIT, "CPU ioWait time".to_string()),
        (CPU_STEAL, "CPU steal time".to_string()),
        (CPU_NICE, "CPU nice time".to_string()),
        (CPU_LOAD1, "CPU load average 1min".to_string()),
        (CPU_LOAD5, "CPU load average 5min".to_string()),
        (CPU_LOAD15, "CPU load average 15min".to_string()),
        (CPU_LOAD1_PERC, "CPU load average 1min (percentage)".to_string()),
        (CPU_LOAD5_PERC, "CPU load average 5min (percentage)".to_string()),
        (CPU_LOAD15_PERC, "CPU load average 15min (percentage)".to_string()),
    ]
}

/// What each resource metric measures, as the help text of the metric.
fn resource_metrics_help(interval: &str) -> HashMap<MetricName, String> {
    interface_help(interval).into_iter().chain(memory_help()).chain(drive_help()).chain(cpu_help()).collect()
}

// Go: func init()
pub fn init_metrics_resource(app: &'static AppState) {
    let tele: &'static TeleState = &app.tele;
    let interval = format!("{}s", RESOURCE_METRICS_COLLECTION_INTERVAL.as_secs() as i64);
    *tele.resource_metrics_help_map.write() = resource_metrics_help(&interval);
    *tele.resource_metrics_groups.write() = vec![
        get_resource_metrics(app),
    ];

    *tele.resource_collector.write() = Some(new_srv_resource_collector(app, tele.resource_metrics_groups.read().clone()));
}


pub fn update_resource_metrics(tele: &TeleState, (sub_sys, name): (MetricSubsystem, MetricName), value: f64, labels: &HashMap<String, String>, is_cumulative: bool) {
    let _g = tele.resource_metrics_map_mu.write();
    let mut rmm = tele.resource_metrics_map.write();
    let mut subsys_metrics = rmm.get(&sub_sys).cloned().unwrap_or_else(ResourceMetrics::new);

    let key = get_resource_key(&name, labels);
    let mut metric = match subsys_metrics.get(&key) {
        Some(metric) => metric.clone(),
        None => ResourceMetric {
            name: name,
            labels: labels.clone(),
            ..Default::default()
        },
    };

    if is_cumulative {
        metric.current = value - metric.cumulative;
        metric.cumulative = value;
    } else {
        metric.current = value;
    }

    // The maximum is of the values of a cycle: the difference of a cumulative value, not the cumulative value itself.
    metric.max = metric.max.max(metric.current);

    metric.sum += metric.current;
    metric.count += 1;

    metric.avg = metric.sum / metric.count as f64;
    subsys_metrics.insert(key, metric);

    rmm.insert(sub_sys, subsys_metrics);
}

// updateDriveIOStats - Updates the drive IO stats by calculating the difference between the current and latest updated values.
pub fn update_drive_io_stats(tele: &TeleState, current_stats: admin_types::DiskIOStats, latest_stats: admin_types::DiskIOStats, labels: &HashMap<String, String>) {
    let diff_in_seconds = SystemTime::now().duration_since(*tele.last_drive_stats_refresh.read()).unwrap_or_default().as_secs_f64();
    if diff_in_seconds == 0.0 {
        // too soon to update the stats
        return;
    }
    let diff_stats = get_diff_stats(&latest_stats, &current_stats);

    update_resource_metrics(tele, (DRIVE_SUBSYSTEM, READS_PER_SEC), diff_stats.read_i_os as f64 / diff_in_seconds, labels, false);
    let read_kib = (diff_stats.read_sectors * SECTOR_SIZE) as f64 / KIB;
    update_resource_metrics(tele, (DRIVE_SUBSYSTEM, READS_KB_PER_SEC), read_kib / diff_in_seconds, labels, false);

    update_resource_metrics(tele, (DRIVE_SUBSYSTEM, WRITES_PER_SEC), diff_stats.write_i_os as f64 / diff_in_seconds, labels, false);
    let write_kib = (diff_stats.write_sectors * SECTOR_SIZE) as f64 / KIB;
    update_resource_metrics(tele, (DRIVE_SUBSYSTEM, WRITES_KB_PER_SEC), write_kib / diff_in_seconds, labels, false);

    let mut rd_await = 0.0;
    if diff_stats.read_i_os > 0 {
        rd_await = diff_stats.read_ticks as f64 / diff_stats.read_i_os as f64;
    }
    update_resource_metrics(tele, (DRIVE_SUBSYSTEM, READS_AWAIT), rd_await, labels, false);

    let mut wr_await = 0.0;
    if diff_stats.write_i_os > 0 {
        wr_await = diff_stats.write_ticks as f64 / diff_stats.write_i_os as f64;
    }
    update_resource_metrics(tele, (DRIVE_SUBSYSTEM, WRITES_AWAIT), wr_await, labels, false);
    update_resource_metrics(tele, (DRIVE_SUBSYSTEM, PERC_UTIL), diff_stats.total_ticks as f64 / (diff_in_seconds * 10.0), labels, false);
}

/// Updates the I/O metrics of the drives from the realtime drive counters.
fn update_drive_io_metrics(tele: &TeleState, realtime: &RealtimeMetrics) {
    let _guard = tele.latest_drive_stats_mu.write();
    let mut latest_drive_stats = tele.latest_drive_stats.write();
    for (drive, drive_metric) in realtime.realtime_metrics.by_disk.iter() {
        let labels: HashMap<String, String> = HashMap::from([("drive".to_string(), drive.clone())]);
        if let Some(latest_stats) = latest_drive_stats.get(drive).cloned() {
            update_drive_io_stats(tele, drive_metric.io_stats.clone(), latest_stats, &labels);
        }
        latest_drive_stats.insert(drive.clone(), drive_metric.io_stats.clone());
    }
    *tele.last_drive_stats_refresh.write() = SystemTime::now();
}

pub async fn collect_drive_metrics(app: &AppState, realtime: &RealtimeMetrics) {
    let tele = &app.tele;
    update_drive_io_metrics(tele, realtime);

    for drive in app.infra.drives.snapshot().iter().flatten() {
        // A drive whose info cannot be read reports nothing.
        let Ok(info) = drive.disk_info(&GLOBAL_CONTEXT, DiskInfoOptions::default()).await else { continue };
        let labels: HashMap<String, String> = HashMap::from([("drive".to_string(), info.endpoint.clone())]);
        update_resource_metrics(tele, (DRIVE_SUBSYSTEM, USED_BYTES), info.used as f64, &labels, false);
        update_resource_metrics(tele, (DRIVE_SUBSYSTEM, TOTAL_BYTES), info.total as f64, &labels, false);
        update_resource_metrics(tele, (DRIVE_SUBSYSTEM, USED_INODES), info.used_inodes as f64, &labels, false);
        update_resource_metrics(tele, (DRIVE_SUBSYSTEM, TOTAL_INODES), (info.free_inodes + info.used_inodes) as f64, &labels, false);
    }
}

/// Feeds the resource metrics of this node from a realtime report.
struct ResourceUpdater<'a> {
    tele: &'a TeleState,
}

impl ResourceUpdater<'_> {
    fn net(&self, net: &admin_types::NetMetrics) {
        let stats = &net.net_stats;
        if stats.name.is_empty() {
            return;
        }
        let labels: HashMap<String, String> = HashMap::from([("interface".to_string(), stats.name.clone())]);
        update_resource_metrics(self.tele, (INTERFACE_SUBSYSTEM, INTERFACE_RX_BYTES), stats.rx_bytes as f64, &labels, true);
        update_resource_metrics(self.tele, (INTERFACE_SUBSYSTEM, INTERFACE_RX_ERRORS), stats.rx_errors as f64, &labels, true);
        update_resource_metrics(self.tele, (INTERFACE_SUBSYSTEM, INTERFACE_TX_BYTES), stats.tx_bytes as f64, &labels, true);
        update_resource_metrics(self.tele, (INTERFACE_SUBSYSTEM, INTERFACE_TX_ERRORS), stats.tx_errors as f64, &labels, true);
    }

    fn mem(&self, mem: &admin_types::MemMetrics) {
        let stats = &mem.info;
        if stats.node_common.addr.is_empty() {
            return;
        }
        let labels: HashMap<String, String> = HashMap::new();
        let used_percent = (stats.used.wrapping_mul(100).wrapping_mul(100) as f64 / stats.total as f64).round() / 100.0;
        let samples = [
            (TOTAL_METRIC, stats.total as f64),
            (Cow::Borrowed(MEM_USED), stats.used as f64),
            (Cow::Borrowed(MEM_USED_PERC), used_percent),
            (Cow::Borrowed(MEM_FREE), stats.free as f64),
            (Cow::Borrowed(MEM_SHARED), stats.shared as f64),
            (Cow::Borrowed(MEM_BUFFERS), stats.buffers as f64),
            (Cow::Borrowed(MEM_AVAILABLE), stats.available as f64),
            (Cow::Borrowed(MEM_CACHE), stats.cache as f64),
        ];
        for (name, value) in samples {
            update_resource_metrics(self.tele, (MEM_SUBSYSTEM, name), value, &labels, false);
        }
    }

    fn cpu(&self, cpu: &admin_types::CPUMetrics) {
        let labels: HashMap<String, String> = HashMap::new();
        let percent = |part: f64, total: f64| (part / total * 100.0 * 100.0).round() / 100.0;
        if let Some(times) = &cpu.times_stat {
            let total = times.user + times.system + times.idle + times.iowait + times.nice + times.steal;
            let samples = [(CPU_USER, times.user), (CPU_SYSTEM, times.system), (CPU_IDLE, times.idle), (CPU_IO_WAIT, times.iowait), (CPU_NICE, times.nice), (CPU_STEAL, times.steal)];
            for (name, time) in samples {
                update_resource_metrics(self.tele, (CPU_SUBSYSTEM, name), percent(time, total), &labels, false);
            }
        }
        let Some(load) = &cpu.load_stat else { return };
        update_resource_metrics(self.tele, (CPU_SUBSYSTEM, CPU_LOAD1), load.load1, &labels, false);
        update_resource_metrics(self.tele, (CPU_SUBSYSTEM, CPU_LOAD5), load.load5, &labels, false);
        update_resource_metrics(self.tele, (CPU_SUBSYSTEM, CPU_LOAD15), load.load15, &labels, false);
        if cpu.cpu_count > 0 {
            let cpu_count = cpu.cpu_count as f64;
            let samples = [(CPU_LOAD1_PERC, load.load1), (CPU_LOAD5_PERC, load.load5), (CPU_LOAD15_PERC, load.load15)];
            for (name, load_average) in samples {
                update_resource_metrics(self.tele, (CPU_SUBSYSTEM, name), (load_average * 100.0 * 100.0 / cpu_count).round() / 100.0, &labels, false);
            }
        }
    }
}

pub async fn collect_local_resource_metrics(app: &AppState) {
    let types = admin_types::METRICS_DISK | admin_types::METRIC_NET | admin_types::METRICS_MEM | admin_types::METRICS_CPU;

    let realtime = collect_local_metrics(app, types, &CollectMetricsOpts::default()).await;
    let updater = ResourceUpdater { tele: &app.tele };
    // only one host expected; it reports each of the types asked for
    for host_metrics in realtime.by_host.values().take(1) {
        host_metrics.metrics.net.iter().for_each(|net| updater.net(net));
        host_metrics.metrics.mem.iter().for_each(|mem| updater.mem(mem));
        host_metrics.metrics.cpu.iter().for_each(|cpu| updater.cpu(cpu));
    }

    collect_drive_metrics(app, &realtime).await;
}

pub async fn init_latest_values(app: &AppState) {
    let tele = &app.tele;
    let realtime = collect_local_metrics(app, admin_types::METRICS_DISK, &CollectMetricsOpts::default()).await;
    let _g = tele.latest_drive_stats_mu.write();
    let mut lds = tele.latest_drive_stats.write();
    *lds = HashMap::new();
    for (drive, dm) in realtime.realtime_metrics.by_disk.iter() {
        lds.insert(drive.clone(), dm.io_stats.clone());
    }
    *tele.last_drive_stats_refresh.write() = SystemTime::now();
}

/// startResourceMetricsCollection - collects the resource metrics of this node at once and then every `interval`, until `ctx` ends.
pub async fn collect_resource_metrics_every(app: &AppState, ctx: &Ctx, interval: Duration) {
    let tele = &app.tele;
    init_latest_values(app).await;

    {
        let _g = tele.resource_metrics_map_mu.write();
        *tele.resource_metrics_map.write() = HashMap::new();
    }
    let mut metrics_timer = Box::pin(tokio::time::sleep(interval));

    collect_local_resource_metrics(app).await;

    loop {
        tokio::select! {
            _ = ctx.cancelled() => {
                return;
            }
            _ = &mut metrics_timer => {
                collect_local_resource_metrics(app).await;

                // Reset the timer for next cycle.
                metrics_timer.as_mut().reset(tokio::time::Instant::now() + interval);
            }
        }
    }
}


#[cfg(test)]
mod tests;
