//! PORT OF go-src/cmd/metrics-v3-cache.go (277 lines)
#![warn(unused_must_use)]

use anyhow::anyhow;
use crate::metrics;
use crate::metrics_v3_system_drive::load_drive_metrics;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_ports::hubs::iam::notify;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_service_core::cmd::{
    BucketEncryptionQueries, BucketMetadataStore, BucketObjectLockQueries, BucketPolicyQueries,
    BucketQuotaQueries, BucketVersioningQueries, cfg, host, infra, load_cpu_metrics,
    load_memory_metrics, types,
};
use s3lite_service_core::cmd::hub_ports::{
    ClusterStorageInfo, LifecycleSysHandle, PeerDirectory, PoolInventory, ReplicationStatsReports,
    drive,
};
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
use std::sync::Arc;
use crate::cmd::CollectMetricsOpts;
use s3lite_types::cmd::DataUsageInfo;
use crate::cmd::DriveIOStatMetrics;
use std::time::Duration;
use std::collections::HashMap;
use std::collections::HashSet;
use s3lite_types::reloc::erasure::HealthOptions;
use s3lite_types::reloc::erasure::HealthResult;
use crate::cmd::KIB;
use crate::cmd::MetricsCache;
use crate::cmd::NodesOnline;
use crate::cmd::RealtimeMetrics;
use anyhow::Result;
use crate::cmd::SECTOR_SIZE;
use crate::cmd::StorageMetrics;
use std::time::SystemTime;
use crate::cmd::collect_local_metrics;
use crate::cmd::get_current_drive_io_stats;
use crate::cmd::get_online_offline_disks_stats;
use crate::cmd::load_data_usage_from_backend;
use s3lite_kernel::domain::kernel::cachevalue;
use s3lite_admin_types as admin_types;


pub fn new_metrics_cache(app: &'static AppState) -> Arc<MetricsCache> {
    Arc::new(MetricsCache {
        data_usage_info: new_data_usage_info_cache(&app.infra),
        eset_health_result: new_e_set_health_result_cache(&app.infra),
        drive_metrics: new_drive_metrics_cache(app),
        memory_metrics: new_memory_metrics_cache(app),
        cpu_metrics: new_cpu_metrics_cache(app),
        cluster_drive_metrics: new_cluster_storage_info_cache(&app.infra),
        nodes_up_down: new_nodes_up_down_cache(&app.notify),
    })
}


pub fn new_nodes_up_down_cache(notify: &'static NotifyState) -> Arc<cachevalue::Cache<NodesOnline>> {
    let load_nodes_up_down = move || -> Result<NodesOnline> {
        let mut nodes = NodesOnline::default();
        let (online, offline) = notify.notification_sys.get_peer_online_count();
        nodes.online = online as isize;
        nodes.offline = offline as isize;
        Ok(nodes)
    };
    cachevalue::new_from_func(
        Duration::from_secs(60),
        cachevalue::Opts { return_last_good: true, ..Default::default() },
        Arc::new(load_nodes_up_down),
    )
}



pub fn new_data_usage_info_cache(infra: &'static InfraState) -> Arc<cachevalue::Cache<DataUsageInfo>> {
    let load_data_usage = move || -> Result<DataUsageInfo> {
        let usage = DataUsageInfo::default();
        let obj_layer = infra.object_layer();
        let Some(obj_layer) = obj_layer else { return Ok(usage) };

        // Collect cluster level object metrics.
        s3lite_rt::block_on(load_data_usage_from_backend(&GLOBAL_CONTEXT.to_token(), obj_layer))
    };
    cachevalue::new_from_func(
        Duration::from_secs(60),
        cachevalue::Opts { return_last_good: true, ..Default::default() },
        Arc::new(load_data_usage),
    )
}

pub fn new_e_set_health_result_cache(infra: &'static InfraState) -> Arc<cachevalue::Cache<HealthResult>> {
    let load_health = move || -> Result<HealthResult> {
        let health = HealthResult::default();
        let obj_layer = infra.object_layer();
        let Some(obj_layer) = obj_layer else { return Ok(health) };

        let health = s3lite_rt::block_on(obj_layer.health(&GLOBAL_CONTEXT, HealthOptions::default()));
        Ok(health)
    };
    cachevalue::new_from_func(
        Duration::from_secs(60),
        cachevalue::Opts { return_last_good: true, ..Default::default() },
        Arc::new(load_health),
    )
}

// The kernel counters restart from zero when a drive is replaced or its stats reset (Go's uint64 subtraction wraps
// there; a debug build panicked in the metrics task instead): a counter that went backwards counts as no activity.
pub fn get_diff_stats(initial_stats: &admin_types::DiskIOStats, current_stats: &admin_types::DiskIOStats) -> admin_types::DiskIOStats {
    admin_types::DiskIOStats {
        read_i_os: current_stats.read_i_os.saturating_sub(initial_stats.read_i_os),
        write_i_os: current_stats.write_i_os.saturating_sub(initial_stats.write_i_os),
        read_sectors: current_stats.read_sectors.saturating_sub(initial_stats.read_sectors),
        write_sectors: current_stats.write_sectors.saturating_sub(initial_stats.write_sectors),
        read_ticks: current_stats.read_ticks.saturating_sub(initial_stats.read_ticks),
        write_ticks: current_stats.write_ticks.saturating_sub(initial_stats.write_ticks),
        total_ticks: current_stats.total_ticks.saturating_sub(initial_stats.total_ticks),
        ..Default::default()
    }
}

pub fn get_drive_io_stat_metrics(io_stats: &admin_types::DiskIOStats, duration: Duration) -> DriveIOStatMetrics {
    let mut metrics = DriveIOStatMetrics::default();
    let duration_secs = duration.as_secs_f64();

    metrics.reads_per_sec = io_stats.read_i_os as f64 / duration_secs;
    metrics.reads_kb_per_sec = io_stats.read_sectors as f64 * SECTOR_SIZE as f64 / KIB / duration_secs;
    if io_stats.read_i_os > 0 {
        metrics.reads_await = io_stats.read_ticks as f64 / io_stats.read_i_os as f64;
    }

    metrics.writes_per_sec = io_stats.write_i_os as f64 / duration_secs;
    metrics.writes_kb_per_sec = io_stats.write_sectors as f64 * SECTOR_SIZE as f64 / KIB / duration_secs;
    if io_stats.write_i_os > 0 {
        metrics.writes_await = io_stats.write_ticks as f64 / io_stats.write_i_os as f64;
    }

    // TotalTicks is in milliseconds
    metrics.perc_util = io_stats.total_ticks as f64 * 100.0 / (duration_secs * 1000.0);

    metrics
}

/// The previous drive I/O counters and when they were taken: the base of the per-second values of the I/O metrics.
#[derive(Default)]
struct PreviousDriveStats {
    stats: Option<HashMap<String, admin_types::DiskIOStats>>,
    taken_at: Option<SystemTime>,
}

/// The I/O metrics of every drive that has previous counters, as per-second values over `elapsed`.
fn per_second_io_metrics(previous: &HashMap<String, admin_types::DiskIOStats>, current: &HashMap<String, admin_types::DiskIOStats>, elapsed: Duration) -> HashMap<String, DriveIOStatMetrics> {
    current
        .iter()
        .filter_map(|(drive, current_stats)| previous.get(drive).map(|previous_stats| (drive.clone(), get_drive_io_stat_metrics(&get_diff_stats(previous_stats, current_stats), elapsed))))
        .collect()
}

impl PreviousDriveStats {
    /// The I/O metrics per drive, as per-second values since the previous counters; remembers `current` for the next call.
    fn io_metrics_since(&mut self, current: HashMap<String, admin_types::DiskIOStats>, now: SystemTime) -> HashMap<String, DriveIOStatMetrics> {
        let elapsed = now.duration_since(self.taken_at.unwrap_or(SystemTime::UNIX_EPOCH)).unwrap_or_default();
        let io_metrics = self.stats.as_ref().filter(|_| elapsed.as_secs_f64() > 1.0).map(|previous| per_second_io_metrics(previous, &current, elapsed)).unwrap_or_default();
        self.stats = Some(current);
        self.taken_at = Some(now);
        io_metrics
    }
}

pub fn new_drive_metrics_cache(app: &'static AppState) -> Arc<cachevalue::Cache<StorageMetrics>> {
    // prevDriveIOStats is used to calculate "per second"
    // values for IOStat related disk metrics e.g. reads/sec.
    let previous_drive_stats: Arc<parking_lot::RwLock<PreviousDriveStats>> = Arc::new(parking_lot::RwLock::new(PreviousDriveStats::default()));

    let load_drive_metrics = move || -> Result<StorageMetrics> {
        let Some(obj_layer) = app.infra.object_layer() else { return Ok(StorageMetrics::default()) };

        let storage_info = s3lite_rt::block_on(obj_layer.local_storage_info(&GLOBAL_CONTEXT, true));
        let (online_drives, offline_drives) = get_online_offline_disks_stats(&storage_info.disks);
        let total_drives = online_drives.merge(&offline_drives);
        let (current_stats, now) = (get_current_drive_io_stats(app), SystemTime::now());
        let io_stats = previous_drive_stats.write().io_metrics_since(current_stats, now);

        Ok(StorageMetrics {
            storage_info,
            online_drives: online_drives.sum() as isize,
            offline_drives: offline_drives.sum() as isize,
            total_drives: total_drives.sum() as isize,
            io_stats,
        })
    };

    cachevalue::new_from_func(
        Duration::from_secs(60),
        cachevalue::Opts { return_last_good: true, ..Default::default() },
        Arc::new(load_drive_metrics),
    )
}

/// The realtime metrics of the given type that this node reports about itself.
fn local_realtime_metrics(app: &'static AppState, types: admin_types::MetricType) -> RealtimeMetrics {
    let host = app.host_ports();
    let options = CollectMetricsOpts { hosts: HashSet::from([host.node.local_node_name()]), ..Default::default() };
    s3lite_rt::block_on(collect_local_metrics(app, types, &options))
}

pub fn new_cpu_metrics_cache(app: &'static AppState) -> Arc<cachevalue::Cache<admin_types::CPUMetrics>> {
    let load_cpu_metrics = move || -> Result<admin_types::CPUMetrics> {
        let realtime = local_realtime_metrics(app, admin_types::METRICS_CPU);
        Ok(realtime.by_host.values().find_map(|host| host.metrics.cpu.clone()).unwrap_or_default())
    };

    cachevalue::new_from_func(
        Duration::from_secs(60),
        cachevalue::Opts { return_last_good: true, ..Default::default() },
        Arc::new(load_cpu_metrics),
    )
}

pub fn new_memory_metrics_cache(app: &'static AppState) -> Arc<cachevalue::Cache<admin_types::MemInfo>> {
    let load_memory_metrics = move || -> Result<admin_types::MemInfo> {
        let realtime = local_realtime_metrics(app, admin_types::METRICS_MEM);
        let reported = realtime.by_host.values().find_map(|host| host.metrics.mem.as_ref().filter(|mem| !mem.info.node_common.addr.is_empty()));
        Ok(reported.map(|mem| mem.info.clone()).unwrap_or_default())
    };

    cachevalue::new_from_func(
        Duration::from_secs(60),
        cachevalue::Opts { return_last_good: true, ..Default::default() },
        Arc::new(load_memory_metrics),
    )
}

pub fn new_cluster_storage_info_cache(infra: &'static InfraState) -> Arc<cachevalue::Cache<StorageMetrics>> {
    let load_storage_info = move || -> Result<StorageMetrics> {
        let Some(obj_layer) = infra.object_layer() else { return Ok(StorageMetrics::default()) };
        let storage_info = s3lite_rt::block_on(obj_layer.storage_info(&GLOBAL_CONTEXT, true));
        let (online_drives, offline_drives) = get_online_offline_disks_stats(&storage_info.disks);
        let total_drives = online_drives.merge(&offline_drives);
        Ok(StorageMetrics {
            storage_info,
            online_drives: online_drives.sum() as isize,
            offline_drives: offline_drives.sum() as isize,
            total_drives: total_drives.sum() as isize,
            ..Default::default()
        })
    };
    cachevalue::new_from_func(
        Duration::from_secs(60),
        cachevalue::Opts { return_last_good: true, ..Default::default() },
        Arc::new(load_storage_info),
    )
}

#[cfg(test)]
mod tests;
