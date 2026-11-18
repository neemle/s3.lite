//! PORT OF go-src/cmd/metrics-v3-cache.go (277 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::internal::cachevalue;
use crate::admin_types;

/// metricsCache - cache for metrics.
///
/// When serving metrics, this cache is passed to the MetricsLoaderFn.
///
/// This cache is used for metrics that would result in network/storage calls.
pub struct MetricsCache {
    pub data_usage_info: Arc<cachevalue::Cache<DataUsageInfo>>,
    pub eset_health_result: Arc<cachevalue::Cache<HealthResult>>,
    pub(crate) drive_metrics: Arc<cachevalue::Cache<StorageMetrics>>,
    pub memory_metrics: Arc<cachevalue::Cache<admin_types::MemInfo>>,
    pub cpu_metrics: Arc<cachevalue::Cache<admin_types::CPUMetrics>>,
    pub(crate) cluster_drive_metrics: Arc<cachevalue::Cache<StorageMetrics>>,
    pub(crate) nodes_up_down: Arc<cachevalue::Cache<NodesOnline>>,
}

pub(crate) fn new_metrics_cache(app: &'static AppState) -> Arc<MetricsCache> {
    Arc::new(MetricsCache {
        data_usage_info: new_data_usage_info_cache(app),
        eset_health_result: new_e_set_health_result_cache(app),
        drive_metrics: new_drive_metrics_cache(app),
        memory_metrics: new_memory_metrics_cache(app),
        cpu_metrics: new_cpu_metrics_cache(app),
        cluster_drive_metrics: new_cluster_storage_info_cache(app),
        nodes_up_down: new_nodes_up_down_cache(&app.notify),
    })
}

#[derive(Debug, Clone, Default)]
pub(crate) struct NodesOnline {
    pub online: isize,
    pub offline: isize,
}

pub(crate) fn new_nodes_up_down_cache(notify: &'static NotifyState) -> Arc<cachevalue::Cache<NodesOnline>> {
    let load_nodes_up_down = move || -> Result<NodesOnline> {
        let mut v = NodesOnline::default();
        let (online, offline) = notify.notification_sys.get_peer_online_count();
        v.online = online as isize;
        v.offline = offline as isize;
        Ok(v)
    };
    cachevalue::new_from_func(
        Duration::from_secs(60),
        cachevalue::Opts { return_last_good: true, ..Default::default() },
        Arc::new(load_nodes_up_down),
    )
}

#[derive(Debug, Clone, Default)]
pub(crate) struct DriveIOStatMetrics {
    pub reads_per_sec: f64,
    pub reads_kb_per_sec: f64,
    pub reads_await: f64,
    pub writes_per_sec: f64,
    pub writes_kb_per_sec: f64,
    pub writes_await: f64,
    pub perc_util: f64,
}

/// storageMetrics - cached storage metrics.
#[derive(Debug, Clone, Default)]
pub(crate) struct StorageMetrics {
    pub storage_info: admin_types::StorageInfo,
    pub io_stats: HashMap<String, DriveIOStatMetrics>,
    pub online_drives: isize,
    pub offline_drives: isize,
    pub total_drives: isize,
}

pub(crate) fn new_data_usage_info_cache(app: &'static AppState) -> Arc<cachevalue::Cache<DataUsageInfo>> {
    let load_data_usage = move || -> Result<DataUsageInfo> {
        let u = DataUsageInfo::default();
        let obj_layer = app.infra.object_layer();
        let Some(obj_layer) = obj_layer else { return Ok(u) };

        // Collect cluster level object metrics.
        s3lite_rt::block_on(load_data_usage_from_backend(&GLOBAL_CONTEXT.to_token(), obj_layer))
    };
    cachevalue::new_from_func(
        Duration::from_secs(60),
        cachevalue::Opts { return_last_good: true, ..Default::default() },
        Arc::new(load_data_usage),
    )
}

pub(crate) fn new_e_set_health_result_cache(app: &'static AppState) -> Arc<cachevalue::Cache<HealthResult>> {
    let load_health = move || -> Result<HealthResult> {
        let r = HealthResult::default();
        let obj_layer = app.infra.object_layer();
        let Some(obj_layer) = obj_layer else { return Ok(r) };

        let r = s3lite_rt::block_on(obj_layer.health(&GLOBAL_CONTEXT, HealthOptions::default()));
        Ok(r)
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

pub(crate) fn get_drive_io_stat_metrics(io_stats: &admin_types::DiskIOStats, duration: Duration) -> DriveIOStatMetrics {
    let mut m = DriveIOStatMetrics::default();
    let duration_secs = duration.as_secs_f64();

    m.reads_per_sec = io_stats.read_i_os as f64 / duration_secs;
    m.reads_kb_per_sec = io_stats.read_sectors as f64 * SECTOR_SIZE as f64 / KIB / duration_secs;
    if io_stats.read_i_os > 0 {
        m.reads_await = io_stats.read_ticks as f64 / io_stats.read_i_os as f64;
    }

    m.writes_per_sec = io_stats.write_i_os as f64 / duration_secs;
    m.writes_kb_per_sec = io_stats.write_sectors as f64 * SECTOR_SIZE as f64 / KIB / duration_secs;
    if io_stats.write_i_os > 0 {
        m.writes_await = io_stats.write_ticks as f64 / io_stats.write_i_os as f64;
    }

    // TotalTicks is in milliseconds
    m.perc_util = io_stats.total_ticks as f64 * 100.0 / (duration_secs * 1000.0);

    m
}

pub(crate) fn new_drive_metrics_cache(app: &'static AppState) -> Arc<cachevalue::Cache<StorageMetrics>> {
    // prevDriveIOStats is used to calculate "per second"
    // values for IOStat related disk metrics e.g. reads/sec.
    // (prevDriveIOStats, prevDriveIOStatsRefreshedAt) guarded by prevDriveIOStatsMu
    let prev_drive_io_stats_mu: Arc<parking_lot::RwLock<(Option<HashMap<String, admin_types::DiskIOStats>>, SystemTime)>> =
        Arc::new(parking_lot::RwLock::new((None, SystemTime::UNIX_EPOCH)));

    let load_drive_metrics = move || -> Result<StorageMetrics> {
        let mut v = StorageMetrics::default();
        let obj_layer = app.infra.object_layer();
        let Some(obj_layer) = obj_layer else { return Ok(v) };

        let storage_info = s3lite_rt::block_on(obj_layer.local_storage_info(&GLOBAL_CONTEXT, true));
        let (online_drives, offline_drives) = get_online_offline_disks_stats(&storage_info.disks);
        let total_drives = online_drives.merge(&offline_drives);

        v = StorageMetrics {
            storage_info,
            online_drives: online_drives.sum() as isize,
            offline_drives: offline_drives.sum() as isize,
            total_drives: total_drives.sum() as isize,
            io_stats: HashMap::new(),
        };

        let current_stats = get_current_drive_io_stats(app);
        let now = SystemTime::now();

        {
            let mut g = prev_drive_io_stats_mu.write();
            if let Some(prev_drive_io_stats) = &g.0 {
                let duration = now.duration_since(g.1).unwrap_or_default();
                if duration.as_secs_f64() > 1.0 {
                    for (d, cs) in &current_stats {
                        if let Some(ps) = prev_drive_io_stats.get(d) {
                            v.io_stats.insert(d.clone(), get_drive_io_stat_metrics(&get_diff_stats(ps, cs), duration));
                        }
                    }
                }
            }

            g.0 = Some(current_stats);
            g.1 = now;
        }

        Ok(v)
    };

    cachevalue::new_from_func(
        Duration::from_secs(60),
        cachevalue::Opts { return_last_good: true, ..Default::default() },
        Arc::new(load_drive_metrics),
    )
}

pub(crate) fn new_cpu_metrics_cache(app: &'static AppState) -> Arc<cachevalue::Cache<admin_types::CPUMetrics>> {
    let load_cpu_metrics = move || -> Result<admin_types::CPUMetrics> {
        let mut v = admin_types::CPUMetrics::default();
        let types = admin_types::METRICS_CPU;

        let m = s3lite_rt::block_on(collect_local_metrics(
            app,
            types,
            &CollectMetricsOpts {
                hosts: HashSet::from([app.rt.local_node_name.read().clone()]),
                ..Default::default()
            },
        ));

        for hm in m.by_host.values() {
            if let Some(cpu) = &hm.metrics.cpu {
                v = cpu.clone();
                break;
            }
        }

        Ok(v)
    };

    cachevalue::new_from_func(
        Duration::from_secs(60),
        cachevalue::Opts { return_last_good: true, ..Default::default() },
        Arc::new(load_cpu_metrics),
    )
}

pub(crate) fn new_memory_metrics_cache(app: &'static AppState) -> Arc<cachevalue::Cache<admin_types::MemInfo>> {
    let load_memory_metrics = move || -> Result<admin_types::MemInfo> {
        let mut v = admin_types::MemInfo::default();
        let types = admin_types::METRICS_MEM;

        let m = s3lite_rt::block_on(collect_local_metrics(
            app,
            types,
            &CollectMetricsOpts {
                hosts: HashSet::from([app.rt.local_node_name.read().clone()]),
                ..Default::default()
            },
        ));

        for hm in m.by_host.values() {
            if let Some(mem) = &hm.metrics.mem
                && !mem.info.node_common.addr.is_empty() {
                    v = mem.info.clone();
                    break;
                }
        }

        Ok(v)
    };

    cachevalue::new_from_func(
        Duration::from_secs(60),
        cachevalue::Opts { return_last_good: true, ..Default::default() },
        Arc::new(load_memory_metrics),
    )
}

pub(crate) fn new_cluster_storage_info_cache(app: &'static AppState) -> Arc<cachevalue::Cache<StorageMetrics>> {
    let load_storage_info = move || -> Result<StorageMetrics> {
        let obj_layer = app.infra.object_layer();
        let Some(obj_layer) = obj_layer else { return Ok(StorageMetrics::default()) };
        let storage_info = s3lite_rt::block_on(obj_layer.storage_info(&GLOBAL_CONTEXT, true));
        let (online_drives, offline_drives) = get_online_offline_disks_stats(&storage_info.disks);
        let total_drives = online_drives.merge(&offline_drives);
        let v = StorageMetrics {
            storage_info,
            online_drives: online_drives.sum() as isize,
            offline_drives: offline_drives.sum() as isize,
            total_drives: total_drives.sum() as isize,
            ..Default::default()
        };
        Ok(v)
    };
    cachevalue::new_from_func(
        Duration::from_secs(60),
        cachevalue::Opts { return_last_good: true, ..Default::default() },
        Arc::new(load_storage_info),
    )
}
