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
pub struct metricsCache {
    pub dataUsageInfo: Arc<cachevalue::Cache<DataUsageInfo>>,
    pub esetHealthResult: Arc<cachevalue::Cache<HealthResult>>,
    pub(crate) driveMetrics: Arc<cachevalue::Cache<storageMetrics>>,
    pub memoryMetrics: Arc<cachevalue::Cache<admin_types::MemInfo>>,
    pub cpuMetrics: Arc<cachevalue::Cache<admin_types::CPUMetrics>>,
    pub(crate) clusterDriveMetrics: Arc<cachevalue::Cache<storageMetrics>>,
    pub(crate) nodesUpDown: Arc<cachevalue::Cache<nodesOnline>>,
}

pub(crate) fn newMetricsCache(app: &'static AppState) -> Arc<metricsCache> {
    Arc::new(metricsCache {
        dataUsageInfo: newDataUsageInfoCache(app),
        esetHealthResult: newESetHealthResultCache(app),
        driveMetrics: newDriveMetricsCache(app),
        memoryMetrics: newMemoryMetricsCache(app),
        cpuMetrics: newCPUMetricsCache(app),
        clusterDriveMetrics: newClusterStorageInfoCache(app),
        nodesUpDown: newNodesUpDownCache(&app.notify),
    })
}

#[derive(Debug, Clone, Default)]
pub(crate) struct nodesOnline {
    pub Online: isize,
    pub Offline: isize,
}

pub(crate) fn newNodesUpDownCache(notify: &'static NotifyState) -> Arc<cachevalue::Cache<nodesOnline>> {
    let loadNodesUpDown = move || -> Result<nodesOnline> {
        let mut v = nodesOnline::default();
        let (online, offline) = notify.notification_sys.GetPeerOnlineCount();
        v.Online = online as isize;
        v.Offline = offline as isize;
        Ok(v)
    };
    cachevalue::NewFromFunc(
        Duration::from_secs(60),
        cachevalue::Opts { ReturnLastGood: true, ..Default::default() },
        Arc::new(loadNodesUpDown),
    )
}

#[derive(Debug, Clone, Default)]
pub(crate) struct driveIOStatMetrics {
    pub readsPerSec: f64,
    pub readsKBPerSec: f64,
    pub readsAwait: f64,
    pub writesPerSec: f64,
    pub writesKBPerSec: f64,
    pub writesAwait: f64,
    pub percUtil: f64,
}

/// storageMetrics - cached storage metrics.
#[derive(Debug, Clone, Default)]
pub(crate) struct storageMetrics {
    pub storageInfo: admin_types::StorageInfo,
    pub ioStats: HashMap<String, driveIOStatMetrics>,
    pub onlineDrives: isize,
    pub offlineDrives: isize,
    pub totalDrives: isize,
}

pub(crate) fn newDataUsageInfoCache(app: &'static AppState) -> Arc<cachevalue::Cache<DataUsageInfo>> {
    let loadDataUsage = move || -> Result<DataUsageInfo> {
        let u = DataUsageInfo::default();
        let objLayer = app.infra.object_layer();
        let Some(objLayer) = objLayer else { return Ok(u) };

        // Collect cluster level object metrics.
        s3lite_rt::block_on(loadDataUsageFromBackend(&GlobalContext.to_token(), objLayer))
    };
    cachevalue::NewFromFunc(
        Duration::from_secs(60),
        cachevalue::Opts { ReturnLastGood: true, ..Default::default() },
        Arc::new(loadDataUsage),
    )
}

pub(crate) fn newESetHealthResultCache(app: &'static AppState) -> Arc<cachevalue::Cache<HealthResult>> {
    let loadHealth = move || -> Result<HealthResult> {
        let r = HealthResult::default();
        let objLayer = app.infra.object_layer();
        let Some(objLayer) = objLayer else { return Ok(r) };

        let r = s3lite_rt::block_on(objLayer.Health(&GlobalContext, HealthOptions::default()));
        Ok(r)
    };
    cachevalue::NewFromFunc(
        Duration::from_secs(60),
        cachevalue::Opts { ReturnLastGood: true, ..Default::default() },
        Arc::new(loadHealth),
    )
}

// The kernel counters restart from zero when a drive is replaced or its stats reset (Go's uint64 subtraction wraps
// there; a debug build panicked in the metrics task instead): a counter that went backwards counts as no activity.
pub fn getDiffStats(initialStats: &admin_types::DiskIOStats, currentStats: &admin_types::DiskIOStats) -> admin_types::DiskIOStats {
    admin_types::DiskIOStats {
        ReadIOs: currentStats.ReadIOs.saturating_sub(initialStats.ReadIOs),
        WriteIOs: currentStats.WriteIOs.saturating_sub(initialStats.WriteIOs),
        ReadSectors: currentStats.ReadSectors.saturating_sub(initialStats.ReadSectors),
        WriteSectors: currentStats.WriteSectors.saturating_sub(initialStats.WriteSectors),
        ReadTicks: currentStats.ReadTicks.saturating_sub(initialStats.ReadTicks),
        WriteTicks: currentStats.WriteTicks.saturating_sub(initialStats.WriteTicks),
        TotalTicks: currentStats.TotalTicks.saturating_sub(initialStats.TotalTicks),
        ..Default::default()
    }
}

pub(crate) fn getDriveIOStatMetrics(ioStats: &admin_types::DiskIOStats, duration: Duration) -> driveIOStatMetrics {
    let mut m = driveIOStatMetrics::default();
    let durationSecs = duration.as_secs_f64();

    m.readsPerSec = ioStats.ReadIOs as f64 / durationSecs;
    m.readsKBPerSec = ioStats.ReadSectors as f64 * sectorSize as f64 / kib / durationSecs;
    if ioStats.ReadIOs > 0 {
        m.readsAwait = ioStats.ReadTicks as f64 / ioStats.ReadIOs as f64;
    }

    m.writesPerSec = ioStats.WriteIOs as f64 / durationSecs;
    m.writesKBPerSec = ioStats.WriteSectors as f64 * sectorSize as f64 / kib / durationSecs;
    if ioStats.WriteIOs > 0 {
        m.writesAwait = ioStats.WriteTicks as f64 / ioStats.WriteIOs as f64;
    }

    // TotalTicks is in milliseconds
    m.percUtil = ioStats.TotalTicks as f64 * 100.0 / (durationSecs * 1000.0);

    m
}

pub(crate) fn newDriveMetricsCache(app: &'static AppState) -> Arc<cachevalue::Cache<storageMetrics>> {
    // prevDriveIOStats is used to calculate "per second"
    // values for IOStat related disk metrics e.g. reads/sec.
    // (prevDriveIOStats, prevDriveIOStatsRefreshedAt) guarded by prevDriveIOStatsMu
    let prevDriveIOStatsMu: Arc<parking_lot::RwLock<(Option<HashMap<String, admin_types::DiskIOStats>>, SystemTime)>> =
        Arc::new(parking_lot::RwLock::new((None, SystemTime::UNIX_EPOCH)));

    let loadDriveMetrics = move || -> Result<storageMetrics> {
        let mut v = storageMetrics::default();
        let objLayer = app.infra.object_layer();
        let Some(objLayer) = objLayer else { return Ok(v) };

        let storageInfo = s3lite_rt::block_on(objLayer.LocalStorageInfo(&GlobalContext, true));
        let (onlineDrives, offlineDrives) = getOnlineOfflineDisksStats(&storageInfo.Disks);
        let totalDrives = onlineDrives.Merge(&offlineDrives);

        v = storageMetrics {
            storageInfo,
            onlineDrives: onlineDrives.Sum() as isize,
            offlineDrives: offlineDrives.Sum() as isize,
            totalDrives: totalDrives.Sum() as isize,
            ioStats: HashMap::new(),
        };

        let currentStats = getCurrentDriveIOStats(app);
        let now = SystemTime::now();

        {
            let mut g = prevDriveIOStatsMu.write();
            if let Some(prevDriveIOStats) = &g.0 {
                let duration = now.duration_since(g.1).unwrap_or_default();
                if duration.as_secs_f64() > 1.0 {
                    for (d, cs) in &currentStats {
                        if let Some(ps) = prevDriveIOStats.get(d) {
                            v.ioStats.insert(d.clone(), getDriveIOStatMetrics(&getDiffStats(ps, cs), duration));
                        }
                    }
                }
            }

            g.0 = Some(currentStats);
            g.1 = now;
        }

        Ok(v)
    };

    cachevalue::NewFromFunc(
        Duration::from_secs(60),
        cachevalue::Opts { ReturnLastGood: true, ..Default::default() },
        Arc::new(loadDriveMetrics),
    )
}

pub(crate) fn newCPUMetricsCache(app: &'static AppState) -> Arc<cachevalue::Cache<admin_types::CPUMetrics>> {
    let loadCPUMetrics = move || -> Result<admin_types::CPUMetrics> {
        let mut v = admin_types::CPUMetrics::default();
        let types = admin_types::MetricsCPU;

        let m = s3lite_rt::block_on(collectLocalMetrics(
            app,
            types,
            &collectMetricsOpts {
                hosts: HashSet::from([app.rt.local_node_name.read().clone()]),
                ..Default::default()
            },
        ));

        for hm in m.ByHost.values() {
            if let Some(cpu) = &hm.Metrics.CPU {
                v = cpu.clone();
                break;
            }
        }

        Ok(v)
    };

    cachevalue::NewFromFunc(
        Duration::from_secs(60),
        cachevalue::Opts { ReturnLastGood: true, ..Default::default() },
        Arc::new(loadCPUMetrics),
    )
}

pub(crate) fn newMemoryMetricsCache(app: &'static AppState) -> Arc<cachevalue::Cache<admin_types::MemInfo>> {
    let loadMemoryMetrics = move || -> Result<admin_types::MemInfo> {
        let mut v = admin_types::MemInfo::default();
        let types = admin_types::MetricsMem;

        let m = s3lite_rt::block_on(collectLocalMetrics(
            app,
            types,
            &collectMetricsOpts {
                hosts: HashSet::from([app.rt.local_node_name.read().clone()]),
                ..Default::default()
            },
        ));

        for hm in m.ByHost.values() {
            if let Some(mem) = &hm.Metrics.Mem
                && !mem.Info.NodeCommon.Addr.is_empty() {
                    v = mem.Info.clone();
                    break;
                }
        }

        Ok(v)
    };

    cachevalue::NewFromFunc(
        Duration::from_secs(60),
        cachevalue::Opts { ReturnLastGood: true, ..Default::default() },
        Arc::new(loadMemoryMetrics),
    )
}

pub(crate) fn newClusterStorageInfoCache(app: &'static AppState) -> Arc<cachevalue::Cache<storageMetrics>> {
    let loadStorageInfo = move || -> Result<storageMetrics> {
        let objLayer = app.infra.object_layer();
        let Some(objLayer) = objLayer else { return Ok(storageMetrics::default()) };
        let storageInfo = s3lite_rt::block_on(objLayer.StorageInfo(&GlobalContext, true));
        let (onlineDrives, offlineDrives) = getOnlineOfflineDisksStats(&storageInfo.Disks);
        let totalDrives = onlineDrives.Merge(&offlineDrives);
        let v = storageMetrics {
            storageInfo,
            onlineDrives: onlineDrives.Sum() as isize,
            offlineDrives: offlineDrives.Sum() as isize,
            totalDrives: totalDrives.Sum() as isize,
            ..Default::default()
        };
        Ok(v)
    };
    cachevalue::NewFromFunc(
        Duration::from_secs(60),
        cachevalue::Opts { ReturnLastGood: true, ..Default::default() },
        Arc::new(loadStorageInfo),
    )
}
