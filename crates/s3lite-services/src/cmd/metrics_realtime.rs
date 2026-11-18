//! PORT OF go-src/cmd/metrics-realtime.go (233 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use crate::admin_types;
use crate::internal::disk;
use crate::internal::net;
use s3lite_ctx::Ctx;
use super::host_stats;

#[derive(Clone, Default)]
pub struct CollectMetricsOpts {
    pub hosts: HashSet<String>,
    pub disks: HashSet<String>,
    pub job_id: String,
    pub dep_id: String,
}

// TODO(port): async because getLocalServerProperty is async in the Rust port.
pub async fn collect_local_metrics(app: &AppState, types: admin_types::MetricType, options: &CollectMetricsOpts) -> RealtimeMetrics {
    let mut m = RealtimeMetrics::default();
    if types == admin_types::METRICS_NONE {
        return m;
    }

    let mut by_host_name = app.rt.srv_addr.read().clone();
    if !options.hosts.is_empty() {
        let endpoints = app.rt.endpoints.read().clone();
        let local_node_name = app.rt.local_node_name.read().clone();
        let server = get_local_server_property(app, endpoints, Some(&local_node_name), false).await;
        if options.hosts.contains(&server.endpoint) {
            by_host_name = server.endpoint;
        } else {
            return m;
        }
    }

    if by_host_name.starts_with(":") && !app.rt.local_node_name.read().starts_with(":") {
        by_host_name = app.rt.local_node_name.read().clone();
    }

    if types.includes(admin_types::METRICS_DISK) {
        m.realtime_metrics.by_disk = HashMap::new();
        let mut aggr = admin_types::DiskMetric {
            collected_at: Timestamp::now(),
            ..Default::default()
        };
        for (name, disk) in collect_local_disks_metrics(app, &options.disks).await {
            m.realtime_metrics.by_disk.insert(name, disk.clone());
            aggr.merge(&disk);
        }
        m.aggregated.metrics.disk = Some(aggr);
    }

    if types.includes(admin_types::METRICS_SCANNER) {
        let metrics = app.scanner.scanner_metrics.report(&app.rt);
        m.aggregated.metrics.scanner = Some(metrics);
    }
    if types.includes(admin_types::METRICS_OS) {
        let metrics = app.tele.os_metrics.report();
        m.aggregated.metrics.os = Some(metrics);
    }
    if types.includes(admin_types::METRICS_BATCH_JOBS) {
        m.aggregated.batch_jobs = Some(app.batch.batch_jobs_metrics.report(&options.job_id));
    }
    if types.includes(admin_types::METRICS_SITE_RESYNC) {
        m.aggregated.metrics.site_resync = app.repl.site_resync_metrics.report(&options.dep_id);
    }
    if types.includes(admin_types::METRIC_NET) {
        m.aggregated.metrics.net = Some(admin_types::NetMetrics {
            collected_at: utc_now(),
            interface_name: app.infra.internode_interface.read().clone(),
            ..Default::default()
        });
        match net::get_interface_net_stats(&app.infra.internode_interface.read()) {
            Err(error) => {
                m.realtime_metrics.errors.push(format!("{}: {}  (nicstats)", by_host_name, error));
            }
            Ok(net_stats) => {
                m.aggregated.metrics.net.as_mut().unwrap().net_stats = net_stats;
            }
        }
    }
    if types.includes(admin_types::METRICS_MEM) {
        m.aggregated.metrics.mem = Some(admin_types::MemMetrics {
            collected_at: utc_now(),
            ..Default::default()
        });
        m.aggregated.metrics.mem.as_mut().unwrap().info = admin_types::get_mem_info(&GLOBAL_CONTEXT, &by_host_name).await;
    }
    if types.includes(admin_types::METRICS_CPU) {
        m.aggregated.metrics.cpu = Some(admin_types::CPUMetrics {
            collected_at: utc_now(),
            ..Default::default()
        });
        match host_stats::cpu_times() {
            Err(error) => {
                m.realtime_metrics.errors.push(format!("{}: {} (cpuTimes)", by_host_name, error));
            }
            Ok(cm) => {
                // not collecting per-cpu stats: the total of all CPUs
                m.aggregated.metrics.cpu.as_mut().unwrap().times_stat = Some(cm);
            }
        }
        m.aggregated.metrics.cpu.as_mut().unwrap().cpu_count = host_stats::logical_cpus() as i32;
        m.aggregated.metrics.cpu.as_mut().unwrap().load_stat = Some(host_stats::load_average());
    }
    if types.includes(admin_types::METRICS_RPC) {
        let gr = app.infra.grid.load();
        match &*gr {
            None => {
                m.realtime_metrics.errors.push(format!("{by_host_name}: Grid not initialized"));
            }
            Some(gr) => {
                let stats = gr.conn_stats();
                m.aggregated.metrics.rpc = Some(stats);
            }
        }
    }
    // Add types...

    // ByHost is a shallow reference, so careful about sharing.
    m.by_host = HashMap::from([(by_host_name.clone(), m.aggregated.clone())]);
    m.realtime_metrics.hosts.push(by_host_name);

    m
}

pub(crate) async fn collect_local_disks_metrics(app: &AppState, disks: &HashSet<String>) -> HashMap<String, admin_types::DiskMetric> {
    let obj_layer = app.infra.object_layer();
    let Some(obj_layer) = obj_layer else { return HashMap::new() };

    let mut metrics: HashMap<String, admin_types::DiskMetric> = HashMap::new();
    let storage_info = obj_layer.local_storage_info(&GLOBAL_CONTEXT, true).await;
    for d in storage_info.disks.iter() {
        if !disks.is_empty()
            && !disks.contains(&d.endpoint) {
                continue;
            }

        if d.state != admin_types::DRIVE_STATE_OK && d.state != admin_types::DRIVE_STATE_UNFORMATTED {
            metrics.insert(d.endpoint.clone(), admin_types::DiskMetric { n_disks: 1, offline: 1, ..Default::default() });
            continue;
        }

        let mut dm = admin_types::DiskMetric::default();
        dm.n_disks = 1;
        if d.healing {
            dm.healing += 1;
        }
        if let Some(dmetrics) = &d.metrics {
            dm.life_time_ops = HashMap::with_capacity(dmetrics.api_calls.len());
            for (k, v) in dmetrics.api_calls.iter() {
                if *v != 0 {
                    dm.life_time_ops.insert(k.clone(), *v);
                }
            }
            dm.last_minute.operations = HashMap::with_capacity(dmetrics.api_calls.len());
            for (k, v) in dmetrics.last_minute.iter() {
                if v.count != 0 {
                    dm.last_minute.operations.insert(k.clone(), v.clone());
                }
            }
        }

        // The call can fail.
        let st = disk::get_drive_stats(d.major, d.minor);
        // Keep the shared cross-platform error handling.
        if let Ok(st) = st {
            dm.io_stats = admin_types::DiskIOStats {
                read_i_os: st.read_i_os,
                read_merges: st.read_merges,
                read_sectors: st.read_sectors,
                read_ticks: st.read_ticks,
                write_i_os: st.write_i_os,
                write_merges: st.write_merges,
                write_sectors: st.write_sectors,
                write_ticks: st.write_ticks,
                current_i_os: st.current_i_os,
                total_ticks: st.total_ticks,
                req_ticks: st.req_ticks,
                discard_i_os: st.discard_i_os,
                discard_merges: st.discard_merges,
                discard_sectors: st.discard_sectors,
                discard_ticks: st.discard_ticks,
                flush_i_os: st.flush_i_os,
                flush_ticks: st.flush_ticks,
                ..Default::default()
            };
        }

        metrics.insert(d.endpoint.clone(), dm);
    }
    metrics
}

pub async fn collect_remote_metrics(app: &AppState, ctx: &Ctx, types: admin_types::MetricType, options: &CollectMetricsOpts) -> RealtimeMetrics {
    let mut m = RealtimeMetrics::default();
    if !app.rt.is_dist_erasure.load(std::sync::atomic::Ordering::SeqCst) {
        return m;
    }
    let all = app.notify.notification_sys.get_metrics(ctx, types, options.clone()).await;
    for remote in all.iter() {
        m.merge(Some(remote));
    }
    m
}
