//! PORT OF go-src/cmd/metrics-realtime.go (233 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use crate::vendor::net_http as http;
use crate::admin_types;
use crate::internal::disk;
use crate::internal::net;
use s3lite_ctx::Ctx;
use super::host_stats;

#[derive(Clone, Default)]
pub struct collectMetricsOpts {
    pub hosts: HashSet<String>,
    pub disks: HashSet<String>,
    pub jobID: String,
    pub depID: String,
}

// TODO(port): async because getLocalServerProperty is async in the Rust port.
pub async fn collectLocalMetrics(app: &AppState, types: admin_types::MetricType, opts: &collectMetricsOpts) -> realtimeMetrics {
    let mut m = realtimeMetrics::default();
    if types == admin_types::MetricsNone {
        return m;
    }

    let mut byHostName = app.rt.srv_addr.read().clone();
    if !opts.hosts.is_empty() {
        let endpoints = app.rt.endpoints.read().clone();
        let localNodeName = app.rt.local_node_name.read().clone();
        let server = getLocalServerProperty(app, endpoints, Some(&http::Request { Host: localNodeName, ..Default::default() }), false).await;
        if opts.hosts.contains(&server.Endpoint) {
            byHostName = server.Endpoint;
        } else {
            return m;
        }
    }

    if byHostName.starts_with(":") && !app.rt.local_node_name.read().starts_with(":") {
        byHostName = app.rt.local_node_name.read().clone();
    }

    if types.Contains(admin_types::MetricsDisk) {
        m.RealtimeMetrics.ByDisk = HashMap::new();
        let mut aggr = admin_types::DiskMetric {
            CollectedAt: Timestamp::now(),
            ..Default::default()
        };
        for (name, disk) in collectLocalDisksMetrics(&opts.disks).await {
            m.RealtimeMetrics.ByDisk.insert(name, disk.clone());
            aggr.Merge(&disk);
        }
        m.Aggregated.Metrics.Disk = Some(aggr);
    }

    if types.Contains(admin_types::MetricsScanner) {
        let metrics = app.scanner.scanner_metrics.report(&app.rt);
        m.Aggregated.Metrics.Scanner = Some(metrics);
    }
    if types.Contains(admin_types::MetricsOS) {
        let metrics = app.tele.os_metrics.report();
        m.Aggregated.Metrics.OS = Some(metrics);
    }
    if types.Contains(admin_types::MetricsBatchJobs) {
        m.Aggregated.BatchJobs = Some(app.batch.batch_jobs_metrics.report(&opts.jobID));
    }
    if types.Contains(admin_types::MetricsSiteResync) {
        m.Aggregated.Metrics.SiteResync = app.repl.site_resync_metrics.report(&opts.depID);
    }
    if types.Contains(admin_types::MetricNet) {
        m.Aggregated.Metrics.Net = Some(admin_types::NetMetrics {
            CollectedAt: UTCNow(),
            InterfaceName: app.infra.internode_interface.read().clone(),
            ..Default::default()
        });
        match net::GetInterfaceNetStats(&app.infra.internode_interface.read()) {
            Err(err) => {
                m.RealtimeMetrics.Errors.push(format!("{}: {}  (nicstats)", byHostName, err));
            }
            Ok(netStats) => {
                m.Aggregated.Metrics.Net.as_mut().unwrap().NetStats = netStats;
            }
        }
    }
    if types.Contains(admin_types::MetricsMem) {
        m.Aggregated.Metrics.Mem = Some(admin_types::MemMetrics {
            CollectedAt: UTCNow(),
            ..Default::default()
        });
        m.Aggregated.Metrics.Mem.as_mut().unwrap().Info = admin_types::GetMemInfo(&GlobalContext, &byHostName).await;
    }
    if types.Contains(admin_types::MetricsCPU) {
        m.Aggregated.Metrics.CPU = Some(admin_types::CPUMetrics {
            CollectedAt: UTCNow(),
            ..Default::default()
        });
        match host_stats::cpu_times() {
            Err(err) => {
                m.RealtimeMetrics.Errors.push(format!("{}: {} (cpuTimes)", byHostName, err));
            }
            Ok(cm) => {
                // not collecting per-cpu stats: the total of all CPUs
                m.Aggregated.Metrics.CPU.as_mut().unwrap().TimesStat = Some(cm);
            }
        }
        m.Aggregated.Metrics.CPU.as_mut().unwrap().CPUCount = host_stats::logical_cpus() as i32;
        m.Aggregated.Metrics.CPU.as_mut().unwrap().LoadStat = Some(host_stats::load_average());
    }
    if types.Contains(admin_types::MetricsRPC) {
        let gr = app.infra.grid.load();
        match &*gr {
            None => {
                m.RealtimeMetrics.Errors.push(format!("{byHostName}: Grid not initialized"));
            }
            Some(gr) => {
                let stats = gr.ConnStats();
                m.Aggregated.Metrics.RPC = Some(stats);
            }
        }
    }
    // Add types...

    // ByHost is a shallow reference, so careful about sharing.
    m.ByHost = HashMap::from([(byHostName.clone(), m.Aggregated.clone())]);
    m.RealtimeMetrics.Hosts.push(byHostName);

    m
}

pub async fn collectLocalDisksMetrics(disks: &HashSet<String>) -> HashMap<String, admin_types::DiskMetric> {
    let objLayer = newObjectLayerFn();
    let Some(objLayer) = objLayer else { return HashMap::new() };

    let mut metrics: HashMap<String, admin_types::DiskMetric> = HashMap::new();
    let storageInfo = objLayer.LocalStorageInfo(&GlobalContext, true).await;
    for d in storageInfo.Disks.iter() {
        if !disks.is_empty()
            && !disks.contains(&d.Endpoint) {
                continue;
            }

        if d.State != admin_types::DriveStateOk && d.State != admin_types::DriveStateUnformatted {
            metrics.insert(d.Endpoint.clone(), admin_types::DiskMetric { NDisks: 1, Offline: 1, ..Default::default() });
            continue;
        }

        let mut dm = admin_types::DiskMetric::default();
        dm.NDisks = 1;
        if d.Healing {
            dm.Healing += 1;
        }
        if let Some(dmetrics) = &d.Metrics {
            dm.LifeTimeOps = HashMap::with_capacity(dmetrics.APICalls.len());
            for (k, v) in dmetrics.APICalls.iter() {
                if *v != 0 {
                    dm.LifeTimeOps.insert(k.clone(), *v);
                }
            }
            dm.LastMinute.Operations = HashMap::with_capacity(dmetrics.APICalls.len());
            for (k, v) in dmetrics.LastMinute.iter() {
                if v.Count != 0 {
                    dm.LastMinute.Operations.insert(k.clone(), v.clone());
                }
            }
        }

        // The call can fail.
        let st = disk::GetDriveStats(d.Major, d.Minor);
        // Keep the shared cross-platform error handling.
        if let Ok(st) = st {
            dm.IOStats = admin_types::DiskIOStats {
                ReadIOs: st.ReadIOs,
                ReadMerges: st.ReadMerges,
                ReadSectors: st.ReadSectors,
                ReadTicks: st.ReadTicks,
                WriteIOs: st.WriteIOs,
                WriteMerges: st.WriteMerges,
                WriteSectors: st.WriteSectors,
                WriteTicks: st.WriteTicks,
                CurrentIOs: st.CurrentIOs,
                TotalTicks: st.TotalTicks,
                ReqTicks: st.ReqTicks,
                DiscardIOs: st.DiscardIOs,
                DiscardMerges: st.DiscardMerges,
                DiscardSectors: st.DiscardSectors,
                DiscardTicks: st.DiscardTicks,
                FlushIOs: st.FlushIOs,
                FlushTicks: st.FlushTicks,
                ..Default::default()
            };
        }

        metrics.insert(d.Endpoint.clone(), dm);
    }
    metrics
}

pub async fn collectRemoteMetrics(app: &AppState, ctx: &Ctx, types: admin_types::MetricType, opts: &collectMetricsOpts) -> realtimeMetrics {
    let mut m = realtimeMetrics::default();
    if !app.rt.is_dist_erasure.load(std::sync::atomic::Ordering::SeqCst) {
        return m;
    }
    let all = app.notify.notification_sys.getMetrics(ctx, types, opts.clone()).await;
    for remote in all.iter() {
        m.Merge(Some(remote));
    }
    m
}
