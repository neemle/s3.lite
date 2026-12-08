use s3lite_admin_types as admin_types;
use crate::cmd::{
    AppState, CLUSTER_METRIC_NAMESPACE, COMMIT_ID, COUNTER_METRIC,
    EXPIRY_INCOMPLETE_TOTAL, EpHealth, GAUGE_METRIC, IAM_SUBSYSTEM,
    ILM_SUBSYSTEM, IlmState, MetricDescription, MetricV2, MetricsGroupOpts, MetricsGroupV2,
    NODE_METRIC_NAMESPACE, ReplState, SCANNER_SUBSYSTEM, VERSION, get_cluster_rep_credential_errors_md,
    get_cluster_rep_link_curr_offline_duration_md, get_cluster_rep_link_latency_avg_md,
    get_cluster_rep_link_latency_curr_md, get_cluster_rep_link_latency_max_md,
    get_cluster_rep_link_online_md, get_cluster_rep_link_total_offline_duration_md,
    get_cluster_repl_active_workers_count_md, get_cluster_repl_avg_active_workers_count_md,
    get_cluster_repl_avg_queued_bytes_md, get_cluster_repl_avg_queued_operations_md,
    get_cluster_repl_avg_transfer_rate_md, get_cluster_repl_curr_queued_bytes_md,
    get_cluster_repl_curr_queued_operations_md, get_cluster_repl_current_transfer_rate_md,
    get_cluster_repl_max_active_workers_count_md, get_cluster_repl_max_queued_bytes_md,
    get_cluster_repl_max_queued_operations_md, get_cluster_repl_max_transfer_rate_md,
    get_cluster_repl_mrf_dropped_bytes_md, get_cluster_repl_mrf_dropped_operations_md,
    get_cluster_repl_mrf_failed_operations_md, get_cluster_repl_proxied_get_failed_operations_md,
    get_cluster_repl_proxied_get_operations_md,
    get_cluster_repl_proxied_get_tagging_failed_operations_md,
    get_cluster_repl_proxied_get_tagging_operations_md,
    get_cluster_repl_proxied_head_failed_operations_md,
    get_cluster_repl_proxied_head_operations_md,
    get_cluster_repl_proxied_put_tagging_failed_operations_md,
    get_cluster_repl_proxied_put_tagging_operations_md,
    get_cluster_repl_proxied_rmv_tagging_failed_operations_md,
    get_cluster_repl_proxied_rmv_tagging_operations_md, get_rep_failed_bytes_last_hour_md,
    get_rep_failed_bytes_last_minute_md, get_rep_failed_bytes_total_md,
    get_rep_failed_operations_last_hour_md, get_rep_failed_operations_last_minute_md,
    get_rep_failed_operations_total_md, get_rep_received_bytes_md, get_rep_received_operations_md,
    get_rep_sent_bytes_md, get_rep_sent_operations_md, get_srv_commit_md, get_srv_version_md, get_transition_active_tasks_md,
    get_transition_missed_tasks_md, get_transition_pending_tasks_md, to_snake,
};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::borrow::Cow;
use s3lite_ctx::Ctx;
use crate::cmd::ScannerMetric::{
    ScannerMetricApplyVersion, ScannerMetricILM, ScannerMetricScanBucketDrive,
    ScannerMetricScanFolder, ScannerMetricScanObject,
};
use s3lite_bucket_rules::internal::bucket::lifecycle;
use std::collections::HashMap;
use s3lite_types::cmd::{
    ReplQNodeStats, TOTAL,
};
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use crate::metrics_v2::md_srv::{expiry_metrics};

/// The transition metrics: all zero until the transition state is up.
fn transition_metrics(ilm: &IlmState) -> Vec<MetricV2> {
    let descriptions = [get_transition_pending_tasks_md(), get_transition_active_tasks_md(), get_transition_missed_tasks_md()];
    let values = ilm.transition_state.as_ref().map_or([0.0; 3], |state| [state.pending_tasks() as f64, state.active_tasks() as f64, state.missed_immediate_tasks() as f64]);
    descriptions.into_iter().zip(values).map(|(description, value)| MetricV2::of(description, value)).collect()
}

pub fn get_ilm_node_metrics(app: &'static AppState) -> Arc<MetricsGroupV2> {
    let mut group = MetricsGroupV2 {
        cache_interval: Duration::from_secs(10),
        ..Default::default()
    };
    group.register_read(app, move |_ctx: Ctx| async move {
        let mut metrics = expiry_metrics(&app.ilm);
        metrics.extend(transition_metrics(&app.ilm));
        for (reason, count) in app.ilm.ilm_incomplete.snapshot().iter() {
            metrics.push(MetricV2::of(MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), ILM_SUBSYSTEM, Cow::Borrowed(EXPIRY_INCOMPLETE_TOTAL), "Total number of ILM expiry attempts since server start that ended without removing what they addressed, by reason; tier_unsupported_skipped counts the scanner's per-drive observations of an expiry of all versions it did not queue".to_string(), COUNTER_METRIC), *count as f64).labelled([("reason", reason.clone())]));
        }
        metrics
    });
    Arc::new(group)
}

pub fn get_scanner_node_metrics(app: &'static AppState) -> Arc<MetricsGroupV2> {
    let mut mg = MetricsGroupV2 {
        cache_interval: Duration::from_secs(10),
        ..Default::default()
    };
    mg.register_read(app, move |_ctx: Ctx| async move {
        let mut metrics: Vec<MetricV2> = vec![
            MetricV2::of(MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), SCANNER_SUBSYSTEM, "objects_scanned".into(), "Total number of unique objects scanned since server uptime".to_string(), COUNTER_METRIC), app.scanner.scanner_metrics.lifetime(ScannerMetricScanObject) as f64),
            MetricV2::of(MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), SCANNER_SUBSYSTEM, "versions_scanned".into(), "Total number of object versions scanned since server uptime".to_string(), COUNTER_METRIC), app.scanner.scanner_metrics.lifetime(ScannerMetricApplyVersion) as f64),
            MetricV2::of(MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), SCANNER_SUBSYSTEM, "directories_scanned".into(), "Total number of directories scanned since server uptime".to_string(), COUNTER_METRIC), app.scanner.scanner_metrics.lifetime(ScannerMetricScanFolder) as f64),
            MetricV2::of(MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), SCANNER_SUBSYSTEM, "bucket_scans_started".into(), "Total number of bucket scans started since server uptime".to_string(), COUNTER_METRIC), (app.scanner.scanner_metrics.lifetime(ScannerMetricScanBucketDrive) + app.scanner.scanner_metrics.active_drives() as u64) as f64),
            MetricV2::of(MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), SCANNER_SUBSYSTEM, "bucket_scans_finished".into(), "Total number of bucket scans finished since server uptime".to_string(), COUNTER_METRIC), app.scanner.scanner_metrics.lifetime(ScannerMetricScanBucketDrive) as f64),
            MetricV2::of(MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), ILM_SUBSYSTEM, "versions_scanned".into(), "Total number of object versions checked for ilm actions since server uptime".to_string(), COUNTER_METRIC), app.scanner.scanner_metrics.lifetime(ScannerMetricILM) as f64),
        ];
        for i in 0..app.scanner.scanner_metrics.actions.len() {
            let action = lifecycle::Action(i as i32);
            let count = app.scanner.scanner_metrics.lifetime_actions(action);
            if count == 0 {
                continue;
            }
            metrics.push(MetricV2::of(MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), ILM_SUBSYSTEM, Cow::Owned(format!("action_count_{}", to_snake(&action.to_string()))), "Total action outcome of lifecycle checks since server uptime".to_string(), COUNTER_METRIC), count as f64));
        }
        metrics
    });
    Arc::new(mg)
}

pub fn get_iam_node_metrics(app: &'static AppState, options: MetricsGroupOpts) -> Arc<MetricsGroupV2> {
    let mut mg = MetricsGroupV2 {
        cache_interval: Duration::from_secs(10),
        metrics_group_opts: options,
        ..Default::default()
    };
    mg.register_read(app, move |_ctx: Ctx| async move {
        let iam_sys = app.iam.iam_sys.read().clone().unwrap();
        let last_sync_time = iam_sys.last_refresh_time_unix_nano();
        let mut since_last_sync_ms: u64 = 0;
        if last_sync_time != 0 {
            since_last_sync_ms = (SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos() as u64 - last_sync_time) / Duration::from_millis(1).as_nanos() as u64;
        }

        let plugin_auth_n_metrics = app.iam.auth_n_plugin.read().clone().unwrap().metrics();
        let metrics: Vec<MetricV2> = vec![
            MetricV2::of(MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), IAM_SUBSYSTEM, "last_sync_duration_millis".into(), "Last successful IAM data sync duration in milliseconds".to_string(), GAUGE_METRIC), iam_sys.last_refresh_duration_milliseconds() as f64),
            MetricV2::of(MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), IAM_SUBSYSTEM, "since_last_sync_millis".into(), "Time (in milliseconds) since last successful IAM data sync".to_string(), GAUGE_METRIC), since_last_sync_ms as f64),
            MetricV2::of(MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), IAM_SUBSYSTEM, "sync_successes".into(), "Number of successful IAM data syncs since server uptime".to_string(), COUNTER_METRIC), iam_sys.total_refresh_successes() as f64),
            MetricV2::of(MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), IAM_SUBSYSTEM, "sync_failures".into(), "Number of failed IAM data syncs since server uptime".to_string(), COUNTER_METRIC), iam_sys.total_refresh_failures() as f64),
            MetricV2::of(MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), IAM_SUBSYSTEM, "plugin_authn_service_last_succ_seconds".into(), "When plugin authentication is configured, returns time (in seconds) since the last successful request to the service".to_string(), GAUGE_METRIC), plugin_auth_n_metrics.last_reachable_secs),
            MetricV2::of(MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), IAM_SUBSYSTEM, "plugin_authn_service_last_fail_seconds".into(), "When plugin authentication is configured, returns time (in seconds) since the last failed request to the service".to_string(), GAUGE_METRIC), plugin_auth_n_metrics.last_unreachable_secs),
            MetricV2::of(MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), IAM_SUBSYSTEM, "plugin_authn_service_total_requests_minute".into(), "When plugin authentication is configured, returns total requests count in the last full minute".to_string(), GAUGE_METRIC), plugin_auth_n_metrics.total_requests as f64),
            MetricV2::of(MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), IAM_SUBSYSTEM, "plugin_authn_service_failed_requests_minute".into(), "When plugin authentication is configured, returns failed requests count in the last full minute".to_string(), GAUGE_METRIC), plugin_auth_n_metrics.failed_requests as f64),
            MetricV2::of(MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), IAM_SUBSYSTEM, "plugin_authn_service_succ_avg_rtt_ms_minute".into(), "When plugin authentication is configured, returns average round-trip-time of successful requests in the last full minute".to_string(), GAUGE_METRIC), plugin_auth_n_metrics.avg_succ_rtt_ms),
            MetricV2::of(MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), IAM_SUBSYSTEM, "plugin_authn_service_succ_max_rtt_ms_minute".into(), "When plugin authentication is configured, returns maximum round-trip-time of successful requests in the last full minute".to_string(), GAUGE_METRIC), plugin_auth_n_metrics.max_succ_rtt_ms),
        ];

        metrics
    });
    Arc::new(mg)
}

//// The queue, worker and transfer metrics of the replication of this node (published at cluster level, common to bucket
/// replication and site replication).
pub(super) fn replication_queue_metrics(repl: &ReplState) -> Vec<MetricV2> {
    repl.replication_stats.clone().map(|replication_stats| queue_metrics(&replication_stats.get_node_queue_stats_summary())).unwrap_or_default()
}

/// The metrics of the replication queue of a node: workers, queued and transferred volume, the most recent failures.
pub(super) fn queue_metrics(queue: &ReplQNodeStats) -> Vec<MetricV2> {
    let queued = &queue.q_stats;
    let has_queue = queued.avg.count > 0.0 || queued.curr.count > 0.0;
    let (current, average, maximum) = if has_queue { (queued.curr.clone(), queued.avg.clone(), queued.max.clone()) } else { Default::default() };
    let (current_rate, average_rate, maximum_rate) = queue.xfer_stats.get(TOTAL).map_or((0.0, 0.0, 0.0), |total| (total.curr, total.avg, total.peak));
    vec![
        MetricV2::of(get_cluster_repl_active_workers_count_md(), queue.active_workers.curr as f64),
        MetricV2::of(get_cluster_repl_avg_active_workers_count_md(), queue.active_workers.avg as f64),
        MetricV2::of(get_cluster_repl_max_active_workers_count_md(), queue.active_workers.max as f64),
        MetricV2::of(get_cluster_repl_curr_queued_operations_md(), current.count),
        MetricV2::of(get_cluster_repl_curr_queued_bytes_md(), current.bytes),
        MetricV2::of(get_cluster_repl_avg_queued_operations_md(), average.count),
        MetricV2::of(get_cluster_repl_avg_queued_bytes_md(), average.bytes),
        MetricV2::of(get_cluster_repl_max_queued_operations_md(), maximum.count),
        MetricV2::of(get_cluster_repl_max_queued_bytes_md(), maximum.bytes),
        MetricV2::of(get_cluster_repl_current_transfer_rate_md(), current_rate),
        MetricV2::of(get_cluster_repl_avg_transfer_rate_md(), average_rate),
        MetricV2::of(get_cluster_repl_max_transfer_rate_md(), maximum_rate),
        MetricV2::of(get_cluster_repl_mrf_failed_operations_md(), queue.mrf_stats.last_failed_count as f64),
        MetricV2::of(get_cluster_repl_mrf_dropped_operations_md(), queue.mrf_stats.total_dropped_count as f64),
        MetricV2::of(get_cluster_repl_mrf_dropped_bytes_md(), queue.mrf_stats.total_dropped_bytes as f64),
    ]
}

/// The metrics of the links to the replication targets, one set per endpoint.
fn replication_link_metrics(repl: &ReplState) -> Vec<MetricV2> {
    link_metrics(&repl.bucket_target_sys.svc_arc().unwrap().health_stats())
}

/// The metrics of the links given what the health checks found of each endpoint.
pub(super) fn link_metrics(health_of_endpoints: &HashMap<String, EpHealth>) -> Vec<MetricV2> {
    let mut metrics = Vec::new();
    for (endpoint, health) in health_of_endpoints {
        let mut current_downtime = Duration::from_secs(0);
        if !health.online && !health.last_online.is_zero() {
            current_downtime = (utc_now() - health.last_online).to_std().unwrap_or_default();
        }
        let samples = [
            (get_cluster_rep_link_latency_curr_md(), health.latency.curr.as_millis() as f64),
            (get_cluster_rep_link_latency_avg_md(), health.latency.avg.as_millis() as f64),
            (get_cluster_rep_link_latency_max_md(), health.latency.peak.as_millis() as f64),
            (get_cluster_rep_link_online_md(), if health.online { 1.0 } else { 0.0 }),
            (get_cluster_rep_link_curr_offline_duration_md(), current_downtime.as_secs() as f64),
            (get_cluster_rep_link_total_offline_duration_md(), std::cmp::max(health.offline_duration, current_downtime).as_secs() as f64),
        ];
        metrics.extend(samples.into_iter().map(|(description, value)| MetricV2::of(description, value).labelled([("endpoint", endpoint.clone())])));
    }
    metrics
}

// replication metrics for each node - published to the cluster endpoint with nodename as label
pub fn get_replication_node_metrics(app: &'static AppState, options: MetricsGroupOpts) -> Arc<MetricsGroupV2> {
    let mut group = MetricsGroupV2 {
        cache_interval: Duration::from_secs(60),
        metrics_group_opts: options,
        ..Default::default()
    };
    group.register_read(app, move |_ctx: Ctx| async move {
        let mut metrics = replication_queue_metrics(&app.repl);
        metrics.extend(replication_link_metrics(&app.repl));
        metrics
    });
    Arc::new(group)
}

/// The metrics of one replication target of the site replication.
pub(super) fn site_target_metrics(stat: &admin_types::SRMetric) -> Vec<MetricV2> {
    let namespace = std::borrow::Cow::Borrowed(CLUSTER_METRIC_NAMESPACE.get());
    let samples = [
        (get_rep_failed_bytes_last_minute_md(namespace.clone()), stat.failed.last_minute.bytes as f64),
        (get_rep_failed_operations_last_minute_md(namespace.clone()), stat.failed.last_minute.count),
        (get_rep_failed_bytes_last_hour_md(namespace.clone()), stat.failed.last_hour.bytes as f64),
        (get_rep_failed_operations_last_hour_md(namespace.clone()), stat.failed.last_hour.count),
        (get_rep_failed_bytes_total_md(namespace.clone()), stat.failed.totals.bytes as f64),
        (get_rep_failed_operations_total_md(namespace.clone()), stat.failed.totals.count),
        (get_rep_sent_bytes_md(namespace.clone()), stat.replicated_size as f64),
        (get_rep_sent_operations_md(namespace.clone()), stat.replicated_count as f64),
    ];
    let mut metrics: Vec<MetricV2> = samples.into_iter().map(|(description, value)| MetricV2::of(description, value).labelled([("endpoint", stat.endpoint.clone())])).collect();
    if let Some(denied) = stat.failed.err_counts.get("AccessDenied") {
        metrics.push(MetricV2::of(get_cluster_rep_credential_errors_md(namespace), *denied as f64).labelled([("endpoint", stat.endpoint.clone())]));
    }
    metrics
}

/// The metrics of the replication proxied to other sites.
pub(super) fn site_proxied_metrics(proxied: &admin_types::ReplProxyMetric) -> Vec<MetricV2> {
    let namespace = std::borrow::Cow::Borrowed(CLUSTER_METRIC_NAMESPACE.get());
    let samples = [
        (get_cluster_repl_proxied_get_operations_md(namespace.clone()), proxied.get_total),
        (get_cluster_repl_proxied_head_operations_md(namespace.clone()), proxied.head_total),
        (get_cluster_repl_proxied_put_tagging_operations_md(namespace.clone()), proxied.put_tag_total),
        (get_cluster_repl_proxied_get_tagging_operations_md(namespace.clone()), proxied.get_tag_total),
        (get_cluster_repl_proxied_rmv_tagging_operations_md(namespace.clone()), proxied.rmv_tag_total),
        (get_cluster_repl_proxied_get_failed_operations_md(namespace.clone()), proxied.get_failed_total),
        (get_cluster_repl_proxied_head_failed_operations_md(namespace.clone()), proxied.head_failed_total),
        (get_cluster_repl_proxied_put_tagging_failed_operations_md(namespace.clone()), proxied.put_tag_failed_total),
        (get_cluster_repl_proxied_get_tagging_failed_operations_md(namespace.clone()), proxied.get_tag_failed_total),
        (get_cluster_repl_proxied_rmv_tagging_failed_operations_md(namespace), proxied.rmv_tag_failed_total),
    ];
    samples.into_iter().map(|(description, count)| MetricV2::of(description, count as f64)).collect()
}

// replication metrics for site replication
pub fn get_replication_site_metrics(app: &'static AppState, options: MetricsGroupOpts) -> Arc<MetricsGroupV2> {
    let mut group = MetricsGroupV2 {
        cache_interval: Duration::from_secs(60),
        metrics_group_opts: options,
        ..Default::default()
    };
    group.register_read(app, move |_ctx: Ctx| async move {
        // metrics pertinent to site replication - overall roll up. The group depends on site replication being enabled,
        // which is all that makes the summary fail: a site that was disabled meanwhile reports an empty summary.
        let summary = app.repl.site_replication_sys.get_site_metrics().await.unwrap_or_default();
        site_summary_metrics(&summary)
    });
    Arc::new(group)
}

/// The metrics of the site replication of this site: what it received, what it sent to each peer and what it proxied.
pub(super) fn site_summary_metrics(summary: &admin_types::SRMetricsSummary) -> Vec<MetricV2> {
    let mut metrics = vec![
        MetricV2::of(get_rep_received_bytes_md(CLUSTER_METRIC_NAMESPACE.get().into()), summary.replica_size as f64),
        MetricV2::of(get_rep_received_operations_md(CLUSTER_METRIC_NAMESPACE.get().into()), summary.replica_count as f64),
    ];
    for stat in summary.metrics.values() {
        metrics.extend(site_target_metrics(stat));
    }
    metrics.extend(site_proxied_metrics(&summary.proxied));
    metrics
}

pub fn get_srv_version_metrics(app: &'static AppState) -> Arc<MetricsGroupV2> {
    let mut mg = MetricsGroupV2 {
        cache_interval: Duration::from_secs(10),
        ..Default::default()
    };
    mg.register_read(app, move |_ctx: Ctx| async move {
        let mut metrics: Vec<MetricV2> = Vec::new();
        metrics.push(MetricV2 {
            description: get_srv_commit_md(),
            variable_labels: HashMap::from([("commit".to_string(), COMMIT_ID.to_string())]),
            ..Default::default()
        });
        metrics.push(MetricV2 {
            description: get_srv_version_md(),
            variable_labels: HashMap::from([("version".to_string(), VERSION.to_string())]),
            ..Default::default()
        });
        metrics
    });
    Arc::new(mg)
}
