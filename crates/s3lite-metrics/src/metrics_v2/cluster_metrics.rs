use crate::cmd::InfraState;
use crate::DataUsageInfoTiers;
use s3lite_admin_types as admin_types;
use crate::cmd::{
    AppState, BUCKET_METRIC_NAMESPACE, CLUSTER_METRIC_NAMESPACE, GAUGE_METRIC,
    ILM_SUBSYSTEM, MetricDescription, MetricV2, MetricsGroupOpts, MetricsGroupV2,
    TRANSITIONED_BYTES, TRANSITIONED_OBJECTS, TRANSITIONED_VERSIONS, V2_METRICS_MAX_BUCKETS, current_replication_stats,
    get_bucket_object_distribution_md, get_bucket_object_versions_md, get_bucket_quota_size,
    get_bucket_rep_latency_md,
    get_bucket_usage_delete_markers_total_md, get_bucket_usage_last_scan_activity_md,
    get_bucket_usage_objects_total_md, get_bucket_usage_quota_total_bytes_md,
    get_bucket_usage_total_bytes_md, get_bucket_usage_versions_total_md,
    get_cluster_buckets_total_md,
    get_cluster_object_distribution_md, get_cluster_object_versions_md,
    get_cluster_rep_credential_errors_md,
    get_cluster_repl_proxied_get_failed_operations_md, get_cluster_repl_proxied_get_operations_md,
    get_cluster_repl_proxied_get_tagging_failed_operations_md,
    get_cluster_repl_proxied_get_tagging_operations_md,
    get_cluster_repl_proxied_head_failed_operations_md,
    get_cluster_repl_proxied_head_operations_md,
    get_cluster_repl_proxied_put_tagging_failed_operations_md,
    get_cluster_repl_proxied_put_tagging_operations_md,
    get_cluster_repl_proxied_rmv_tagging_failed_operations_md,
    get_cluster_repl_proxied_rmv_tagging_operations_md,
    get_cluster_usage_delete_markers_total_md, get_cluster_usage_objects_total_md,
    get_cluster_usage_total_bytes_md, get_cluster_usage_versions_total_md,
    get_node_drive_api_latency_md, get_node_drive_availability_errors_md,
    get_node_drive_free_bytes_md, get_node_drive_io_errors_md, get_node_drive_timeout_errors_md,
    get_node_drive_total_bytes_md, get_node_drive_used_bytes_md, get_node_drive_waiting_iomd,
    get_node_drives_free_inodes_md, get_rep_failed_bytes_last_hour_md,
    get_rep_failed_bytes_last_minute_md, get_rep_failed_bytes_total_md,
    get_rep_failed_operations_last_hour_md, get_rep_failed_operations_last_minute_md,
    get_rep_failed_operations_total_md, get_rep_received_bytes_md, get_rep_received_operations_md,
    get_rep_sent_bytes_md, get_rep_sent_operations_md,
    get_usage_last_scan_activity_md,
    load_data_usage_from_backend, map_keys_sorted, metrics_log_if,
    time_since_nanos,
};
use std::sync::Arc;
use std::time::Duration;
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use s3lite_types::cmd::{
    BucketReplicationStat, BucketReplicationStats, BucketStats, BucketUsageInfo, DataUsageInfo,
};
use crate::metrics_v2::cluster_usage::ClusterUsage;

/// Adds the counts of `counts` to the running `totals`, per bucket of the histogram.
pub(super) fn add_histogram(totals: &mut HashMap<String, u64>, counts: &HashMap<String, u64>) {
    for (range, count) in counts.iter() {
        *totals.entry(range.clone()).or_insert(0) += *count;
    }
}

/// The totals over all buckets of a data usage scan, as metrics.
pub(super) fn cluster_usage_metrics(data_usage_info: &DataUsageInfo) -> Vec<MetricV2> {
    let totals = ClusterUsage::of(data_usage_info);
    vec![
        MetricV2::of(get_cluster_usage_total_bytes_md(), totals.size as f64),
        MetricV2::of(get_cluster_usage_objects_total_md(), totals.objects_count as f64),
        MetricV2::of(get_cluster_usage_versions_total_md(), totals.versions_count as f64),
        MetricV2::of(get_cluster_usage_delete_markers_total_md(), totals.delete_markers_count as f64),
        MetricV2::histogram(get_cluster_object_distribution_md(), "range", totals.object_sizes_histogram),
        MetricV2::histogram(get_cluster_object_versions_md(), "range", totals.object_versions_histogram),
        MetricV2::of(get_cluster_buckets_total_md(), totals.buckets_count as f64),
    ]
}

pub fn get_cluster_usage_metrics(app: &'static AppState, options: MetricsGroupOpts) -> Arc<MetricsGroupV2> {
    let mut group = MetricsGroupV2 {
        cache_interval: Duration::from_secs(60),
        metrics_group_opts: options,
        ..Default::default()
    };
    group.register_read(app, move |ctx: Ctx| async move {
        // The group depends on the object layer: it is up when this runs.
        let obj_layer = app.infra.object_layer().unwrap();

        let data_usage_info = match load_data_usage_from_backend(&ctx.to_token(), obj_layer).await {
            Ok(data_usage_info) => data_usage_info,
            Err(error) => {
                metrics_log_if(&ctx, error, &[]);
                return Vec::new();
            }
        };

        // data usage has not captured any data yet.
        if data_usage_info.last_update.is_zero() {
            return Vec::new();
        }

        let mut metrics = vec![MetricV2::of(get_usage_last_scan_activity_md(), time_since_nanos(data_usage_info.last_update))];
        metrics.extend(cluster_usage_metrics(&data_usage_info));
        metrics
    });
    Arc::new(group)
}

/// The usage metrics of one bucket.
pub(super) fn bucket_usage_metrics(bucket: &str, usage: &BucketUsageInfo, quota_size: u64) -> Vec<MetricV2> {
    let mut samples = vec![
        (get_bucket_usage_total_bytes_md(), usage.size as f64),
        (get_bucket_usage_objects_total_md(), usage.objects_count as f64),
        (get_bucket_usage_versions_total_md(), usage.versions_count as f64),
        (get_bucket_usage_delete_markers_total_md(), usage.delete_markers_count as f64),
    ];
    if quota_size > 0 {
        samples.push((get_bucket_usage_quota_total_bytes_md(), quota_size as f64));
    }
    samples.into_iter().map(|(description, value)| MetricV2::of(description, value).labelled([("bucket", bucket.to_string())])).collect()
}

/// The replica and proxy metrics of one bucket; the failed proxy counters carry no bucket label.
pub(super) fn bucket_replica_metrics(bucket: &str, stats: &BucketStats) -> Vec<MetricV2> {
    let (replication, proxy) = (&stats.replication_stats, &stats.proxy_stats);
    let labelled = [
        (get_rep_received_bytes_md(BUCKET_METRIC_NAMESPACE.get().into()), replication.replica_size as f64),
        (get_rep_received_operations_md(BUCKET_METRIC_NAMESPACE.get().into()), replication.replica_count as f64),
        (get_cluster_repl_proxied_get_operations_md(BUCKET_METRIC_NAMESPACE.get().into()), proxy.get_total as f64),
        (get_cluster_repl_proxied_head_operations_md(BUCKET_METRIC_NAMESPACE.get().into()), proxy.head_total as f64),
        (get_cluster_repl_proxied_put_tagging_operations_md(BUCKET_METRIC_NAMESPACE.get().into()), proxy.put_tag_total as f64),
        (get_cluster_repl_proxied_get_tagging_operations_md(BUCKET_METRIC_NAMESPACE.get().into()), proxy.get_tag_total as f64),
        (get_cluster_repl_proxied_rmv_tagging_operations_md(BUCKET_METRIC_NAMESPACE.get().into()), proxy.rmv_tag_total as f64),
    ];
    let unlabelled = [
        (get_cluster_repl_proxied_get_failed_operations_md(BUCKET_METRIC_NAMESPACE.get().into()), proxy.get_failed_total as f64),
        (get_cluster_repl_proxied_head_failed_operations_md(BUCKET_METRIC_NAMESPACE.get().into()), proxy.head_failed_total as f64),
        (get_cluster_repl_proxied_put_tagging_failed_operations_md(BUCKET_METRIC_NAMESPACE.get().into()), proxy.put_tag_failed_total as f64),
        (get_cluster_repl_proxied_get_tagging_failed_operations_md(BUCKET_METRIC_NAMESPACE.get().into()), proxy.get_tag_failed_total as f64),
        (get_cluster_repl_proxied_rmv_tagging_failed_operations_md(BUCKET_METRIC_NAMESPACE.get().into()), proxy.rmv_tag_failed_total as f64),
    ];
    let mut metrics: Vec<MetricV2> = labelled.into_iter().map(|(description, value)| MetricV2::of(description, value).labelled([("bucket", bucket.to_string())])).collect();
    metrics.extend(unlabelled.into_iter().map(|(description, value)| MetricV2::of(description, value)));
    metrics
}

/// The metrics of the replication of one bucket to one target.
pub(super) fn bucket_target_metrics(bucket: &str, target_arn: &str, stat: &BucketReplicationStat) -> Vec<MetricV2> {
    let samples = [
        (get_rep_failed_bytes_last_minute_md(BUCKET_METRIC_NAMESPACE.get().into()), stat.failed.last_minute.bytes as f64),
        (get_rep_failed_operations_last_minute_md(BUCKET_METRIC_NAMESPACE.get().into()), stat.failed.last_minute.count),
        (get_rep_failed_bytes_last_hour_md(BUCKET_METRIC_NAMESPACE.get().into()), stat.failed.last_hour.bytes as f64),
        (get_rep_failed_operations_last_hour_md(BUCKET_METRIC_NAMESPACE.get().into()), stat.failed.last_hour.count),
        (get_rep_failed_bytes_total_md(BUCKET_METRIC_NAMESPACE.get().into()), stat.failed.totals.bytes as f64),
        (get_rep_failed_operations_total_md(BUCKET_METRIC_NAMESPACE.get().into()), stat.failed.totals.count),
        (get_rep_sent_bytes_md(BUCKET_METRIC_NAMESPACE.get().into()), stat.replicated_size as f64),
        (get_rep_sent_operations_md(BUCKET_METRIC_NAMESPACE.get().into()), stat.replicated_count as f64),
    ];
    let labels = || [("bucket", bucket.to_string()), ("targetArn", target_arn.to_string())];
    let mut metrics: Vec<MetricV2> = samples.into_iter().map(|(description, value)| MetricV2::of(description, value).labelled(labels())).collect();
    metrics.push(MetricV2::histogram(get_bucket_rep_latency_md(), "range", stat.latency.get_upload_latency()).labelled([("bucket", bucket.to_string()), ("operation", "upload".to_string()), ("targetArn", target_arn.to_string())]));
    if let Some(denied) = stat.failed.err_counts.get("AccessDenied") {
        metrics.push(MetricV2::of(get_cluster_rep_credential_errors_md(BUCKET_METRIC_NAMESPACE.get().into()), *denied as f64).labelled(labels()));
    }
    metrics
}

/// The replication metrics of one bucket.
pub(super) fn bucket_replication_metrics(bucket: &str, bucket_stats: Option<&BucketStats>) -> Vec<MetricV2> {
    let mut metrics = Vec::new();
    let mut replication = BucketReplicationStats::default();
    if let Some(stats) = bucket_stats {
        replication = stats.replication_stats.clone();
        metrics.extend(bucket_replica_metrics(bucket, stats));
    }
    if replication.has_replication_usage() {
        for (arn, stat) in replication.stats.iter() {
            metrics.extend(bucket_target_metrics(bucket, arn, stat));
        }
    }
    metrics
}

/// The result of the last data usage scan; none when it failed or has not captured any data yet.
async fn captured_data_usage(infra: &InfraState, ctx: &Ctx) -> Option<DataUsageInfo> {
    match load_data_usage_from_backend(&ctx.to_token(), infra.object_layer().unwrap()).await {
        Ok(data_usage_info) => Some(data_usage_info).filter(|data_usage_info| !data_usage_info.last_update.is_zero()),
        Err(error) => {
            metrics_log_if(ctx, error, &[]);
            None
        }
    }
}

/// The usage and replication metrics of the buckets a data usage scan found.
async fn all_bucket_usage_metrics(app: &AppState, ctx: &Ctx) -> Vec<MetricV2> {
    let Some(data_usage_info) = captured_data_usage(&app.infra, ctx).await else {
        return Vec::new();
    };
    let mut metrics = vec![MetricV2::of(get_bucket_usage_last_scan_activity_md(), time_since_nanos(data_usage_info.last_update))];
    let site_replication = app.repl.site_replication_sys.is_enabled();
    let mut bucket_repl_stats: HashMap<String, BucketStats> = HashMap::new();
    if !site_replication {
        bucket_repl_stats = current_replication_stats(&app.repl).get_all_latest(&data_usage_info.buckets_usage).await.unwrap_or_default();
    }
    let mut buckets = map_keys_sorted(&data_usage_info.buckets_usage);
    buckets.truncate(V2_METRICS_MAX_BUCKETS);
    for bucket in buckets.iter() {
        let usage = &data_usage_info.buckets_usage[bucket];
        let quota = app.buckets.bucket_quota_sys.clone().unwrap().get_value(ctx, bucket).await.unwrap_or_default();

        metrics.extend(bucket_usage_metrics(bucket, usage, get_bucket_quota_size(quota.as_deref())));
        if !site_replication {
            metrics.extend(bucket_replication_metrics(bucket, bucket_repl_stats.get(bucket)));
        }
        metrics.push(MetricV2::histogram(get_bucket_object_distribution_md(), "range", usage.object_sizes_histogram.clone()).labelled([("bucket", bucket.clone())]));
        metrics.push(MetricV2::histogram(get_bucket_object_versions_md(), "range", usage.object_versions_histogram.clone()).labelled([("bucket", bucket.clone())]));
    }
    metrics
}

pub fn get_bucket_usage_metrics(app: &'static AppState, options: MetricsGroupOpts) -> Arc<MetricsGroupV2> {
    let mut group = MetricsGroupV2 {
        cache_interval: Duration::from_secs(60),
        metrics_group_opts: options,
        ..Default::default()
    };
    group.register_read(app, move |ctx: Ctx| async move { all_bucket_usage_metrics(app, &ctx).await });
    Arc::new(group)
}

pub fn get_cluster_transitioned_bytes_md() -> MetricDescription {
    MetricDescription::new(CLUSTER_METRIC_NAMESPACE.get().into(), ILM_SUBSYSTEM, TRANSITIONED_BYTES, "Total bytes transitioned to a tier".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_transitioned_objects_md() -> MetricDescription {
    MetricDescription::new(CLUSTER_METRIC_NAMESPACE.get().into(), ILM_SUBSYSTEM, TRANSITIONED_OBJECTS, "Total number of objects transitioned to a tier".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_transitioned_versions_md() -> MetricDescription {
    MetricDescription::new(CLUSTER_METRIC_NAMESPACE.get().into(), ILM_SUBSYSTEM, TRANSITIONED_VERSIONS, "Total number of versions transitioned to a tier".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_tier_metrics(app: &'static AppState, options: MetricsGroupOpts) -> Arc<MetricsGroupV2> {
    let mut mg = MetricsGroupV2 {
        cache_interval: Duration::from_secs(60),
        metrics_group_opts: options,
        ..Default::default()
    };
    mg.register_read(app, move |ctx: Ctx| async move {
        let metrics: Vec<MetricV2> = Vec::new();
        let obj_layer = app.infra.object_layer();

        if app.tiers.tier_config_mgr.read().clone().unwrap().empty() {
            return metrics;
        }

        let dui = match load_data_usage_from_backend(&ctx.to_token(), obj_layer.unwrap()).await {
            Ok(data_usage) => data_usage,
            Err(error) => {
                metrics_log_if(&ctx, error, &[]);
                return metrics;
            }
        };
        // data usage has not captured any tier stats yet.
        if dui.tier_stats.is_none() {
            return metrics;
        }

        dui.tier_metrics()
    });
    Arc::new(mg)
}

/// The metrics of one local drive: its capacity and, when it reports them, its errors and latencies.
pub(super) fn local_drive_metrics(disk: &admin_types::Disk) -> Vec<MetricV2> {
    let drive_labelled = |description: MetricDescription, value: f64| MetricV2::of(description, value).labelled([("drive", disk.drive_path.clone())]);
    let mut metrics = vec![
        drive_labelled(get_node_drive_used_bytes_md(), disk.used_space as f64),
        drive_labelled(get_node_drive_free_bytes_md(), disk.available_space as f64),
        drive_labelled(get_node_drive_total_bytes_md(), disk.total_space as f64),
        drive_labelled(get_node_drives_free_inodes_md(), disk.free_inodes as f64),
    ];
    if let Some(drive_metrics) = &disk.metrics {
        metrics.push(drive_labelled(get_node_drive_timeout_errors_md(), drive_metrics.total_errors_timeout as f64));
        metrics.push(drive_labelled(get_node_drive_io_errors_md(), (drive_metrics.total_errors_availability - drive_metrics.total_errors_timeout) as f64));
        metrics.push(drive_labelled(get_node_drive_availability_errors_md(), drive_metrics.total_errors_availability as f64));
        metrics.push(drive_labelled(get_node_drive_waiting_iomd(), drive_metrics.total_waiting as f64));
        for (api_name, latency) in drive_metrics.last_minute.iter() {
            metrics.push(MetricV2::of(get_node_drive_api_latency_md(), latency.avg().as_micros() as f64).labelled([("drive", disk.drive_path.clone()), ("api", format!("storage.{api_name}"))]));
        }
    }
    metrics
}
