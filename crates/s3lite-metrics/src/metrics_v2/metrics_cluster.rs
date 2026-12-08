use crate::cmd::GLOBAL_CONTEXT;
use s3lite_admin_types as admin_types;
use s3lite_promkit as prom;
use crate::cmd::{
    AppState, BUCKET_METRIC_NAMESPACE, CLUSTER_METRIC_NAMESPACE, COUNTER_METRIC,
    CollectMetricsOpts, GAUGE_METRIC, KMS_ONLINE, KMS_REQUESTS_ERROR, KMS_REQUESTS_FAIL,
    KMS_REQUESTS_SUCCESS, KMS_SUBSYSTEM, MetricDescription, MetricV2, MetricsGroupOpts, MetricsGroupV2, RealtimeMetrics, SERVER_DEBUG_LOG,
    WEBHOOK_FAILED_MESSAGES, WEBHOOK_ONLINE, WEBHOOK_QUEUE_LENGTH, WEBHOOK_SUBSYSTEM,
    WEBHOOK_TOTAL_MESSAGES, bug_log_if, collect_local_metrics,
    collect_remote_metrics,
    get_cluster_capacity_free_bytes_md, get_cluster_capacity_total_bytes_md,
    get_cluster_capacity_usage_bytes_md, get_cluster_capacity_usage_free_bytes_md,
    get_cluster_drives_offline_total_md, get_cluster_drives_online_total_md,
    get_cluster_drives_total_md, get_node_drives_offline_total_md,
    get_node_drives_online_total_md, get_node_drives_total_md, get_node_rrs_parity_md,
    get_node_standard_parity_md, get_online_offline_disks_stats, get_total_capacity, get_total_capacity_free,
    get_total_usable_capacity, get_total_usable_capacity_free, to_snake,
};
use std::sync::Arc;
use std::time::Duration;
use std::borrow::Cow;
use anyhow::anyhow;
use s3lite_ctx::Ctx;
use crate::internal::logger;
use s3lite_types::reloc::erasure::{HealthOptions, HealthResultESHealth};
use crate::metrics_v2::cluster_metrics::local_drive_metrics;
use crate::metrics_v2::metrics_handler::{collect_metric_logging};

pub fn get_local_storage_metrics(app: &'static AppState, options: MetricsGroupOpts) -> Arc<MetricsGroupV2> {
    let mut group = MetricsGroupV2 {
        cache_interval: Duration::from_secs(60),
        metrics_group_opts: options,
        ..Default::default()
    };
    group.register_read(app, move |ctx: Ctx| async move {
        let obj_layer = app.infra.object_layer().unwrap();

        let storage_info = obj_layer.local_storage_info(&ctx, true).await;
        let (online_drives, offline_drives) = get_online_offline_disks_stats(&storage_info.disks);
        let total_drives = online_drives.merge(&offline_drives);

        let mut metrics: Vec<MetricV2> = storage_info.disks.iter().flat_map(local_drive_metrics).collect();
        metrics.extend([
            MetricV2::of(get_node_drives_offline_total_md(), offline_drives.sum() as f64),
            MetricV2::of(get_node_drives_online_total_md(), online_drives.sum() as f64),
            MetricV2::of(get_node_drives_total_md(), total_drives.sum() as f64),
            MetricV2::of(get_node_standard_parity_md(), storage_info.backend.standard_sc_parity as f64),
            MetricV2::of(get_node_rrs_parity_md(), storage_info.backend.rrsc_parity as f64),
        ]);
        metrics
    });
    Arc::new(group)
}

pub fn get_cluster_write_quorum_md() -> MetricDescription {
    MetricDescription::new(CLUSTER_METRIC_NAMESPACE.get().into(), Cow::Borrowed("write"), Cow::Borrowed("quorum"), "Maximum write quorum across all pools and sets".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_health_status_md() -> MetricDescription {
    MetricDescription::new(CLUSTER_METRIC_NAMESPACE.get().into(), Cow::Borrowed("health"), Cow::Borrowed("status"), "Get current cluster health status".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_erasure_set_health_status_md() -> MetricDescription {
    MetricDescription::new(CLUSTER_METRIC_NAMESPACE.get().into(), Cow::Borrowed("health"), Cow::Borrowed("erasure_set_status"), "Get current health status for this erasure set".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_erasure_set_read_quorum_md() -> MetricDescription {
    MetricDescription::new(CLUSTER_METRIC_NAMESPACE.get().into(), Cow::Borrowed("health"), Cow::Borrowed("erasure_set_read_quorum"), "Get the read quorum for this erasure set".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_erasure_set_write_quorum_md() -> MetricDescription {
    MetricDescription::new(CLUSTER_METRIC_NAMESPACE.get().into(), Cow::Borrowed("health"), Cow::Borrowed("erasure_set_write_quorum"), "Get the write quorum for this erasure set".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_erasure_set_online_drives_md() -> MetricDescription {
    MetricDescription::new(CLUSTER_METRIC_NAMESPACE.get().into(), Cow::Borrowed("health"), Cow::Borrowed("erasure_set_online_drives"), "Get the count of the online drives in this erasure set".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_erasure_set_healing_drives_md() -> MetricDescription {
    MetricDescription::new(CLUSTER_METRIC_NAMESPACE.get().into(), Cow::Borrowed("health"), Cow::Borrowed("erasure_set_healing_drives"), "Get the count of healing drives of this erasure set".to_string(), GAUGE_METRIC)
}

/// The metrics of one erasure set of the cluster health.
pub(super) fn erasure_set_health_metrics(set_health: &HealthResultESHealth) -> Vec<MetricV2> {
    let samples = [
        (get_cluster_erasure_set_read_quorum_md(), set_health.read_quorum as f64),
        (get_cluster_erasure_set_write_quorum_md(), set_health.write_quorum as f64),
        (get_cluster_erasure_set_online_drives_md(), set_health.healthy_drives as f64),
        (get_cluster_erasure_set_healing_drives_md(), set_health.healing_drives as f64),
        (get_cluster_erasure_set_health_status_md(), if set_health.healthy { 1.0 } else { 0.0 }),
    ];
    samples
        .into_iter()
        .map(|(description, value)| MetricV2::of(description, value).labelled([("pool", set_health.pool_id.to_string()), ("set", set_health.set_id.to_string())]))
        .collect()
}

pub fn get_cluster_health_metrics(app: &'static AppState, options: MetricsGroupOpts) -> Arc<MetricsGroupV2> {
    let mut group = MetricsGroupV2 {
        cache_interval: Duration::from_secs(10),
        metrics_group_opts: options,
        ..Default::default()
    };
    group.register_read(app, move |ctx: Ctx| async move {
        let obj_layer = app.infra.object_layer().unwrap();
        let result = obj_layer.health(&ctx, HealthOptions::default()).await;

        let mut metrics = vec![
            MetricV2::of(get_cluster_write_quorum_md(), result.write_quorum as f64),
            MetricV2::of(get_cluster_health_status_md(), if result.healthy { 1.0 } else { 0.0 }),
        ];
        metrics.extend(result.es_health.iter().flat_map(erasure_set_health_metrics));
        metrics
    });

    Arc::new(group)
}

/// The objects a batch job of this metric completed and failed, and the bucket it works on.
pub(super) fn batch_job_progress(job_metric: &admin_types::JobMetric) -> (f64, f64, String) {
    let progress = match admin_types::BatchJobType::from(job_metric.job_type.as_str()) {
        admin_types::BATCH_JOB_REPLICATE => job_metric.replicate.as_ref().map(|info| (info.objects, info.objects_failed, info.bucket.clone())),
        admin_types::BATCH_JOB_KEY_ROTATE => job_metric.key_rotate.as_ref().map(|info| (info.objects, info.objects_failed, info.bucket.clone())),
        admin_types::BATCH_JOB_EXPIRE => job_metric.expired.as_ref().map(|info| (info.objects, info.objects_failed, info.bucket.clone())),
        _ => None,
    };
    progress.map_or((0.0, 0.0, String::new()), |(objects, objects_failed, bucket)| (objects as f64, objects_failed as f64, bucket))
}

pub fn get_batch_jobs_metrics(app: &'static AppState, options: MetricsGroupOpts) -> Arc<MetricsGroupV2> {
    let mut group = MetricsGroupV2 {
        cache_interval: Duration::from_secs(10),
        metrics_group_opts: options,
        ..Default::default()
    };

    group.register_read(app, move |ctx: Ctx| async move {
        let mut metrics: Vec<MetricV2> = Vec::new();
        let mut realtime = RealtimeMetrics::default();
        let local = collect_local_metrics(app, admin_types::METRICS_BATCH_JOBS, &CollectMetricsOpts::default()).await;
        realtime.merge(Some(&local));

        let remote = collect_remote_metrics(&app.notify, app.host_ports(), &ctx, admin_types::METRICS_BATCH_JOBS, &CollectMetricsOpts::default()).await;
        realtime.merge(Some(&remote));

        let jobs = realtime.aggregated.batch_jobs.map(|report| report.jobs).unwrap_or_default();
        for job in jobs.values() {
            let job_type = to_snake(&job.job_metric.job_type);
            let (objects, objects_failed, bucket) = batch_job_progress(&job.job_metric);
            let labels = || [("bucket", bucket.clone()), ("jobId", job.job_metric.job_id.clone())];
            metrics.push(MetricV2::of(MetricDescription::new(BUCKET_METRIC_NAMESPACE.get().into(), "batch".into(), Cow::Owned(format!("{job_type}_objects")), format!("Get successfully completed batch job {job_type}objects"), COUNTER_METRIC), objects).labelled(labels()));
            metrics.push(MetricV2::of(MetricDescription::new(BUCKET_METRIC_NAMESPACE.get().into(), "batch".into(), Cow::Owned(format!("{job_type}_objects_failed")), format!("Get failed batch job {job_type}objects"), COUNTER_METRIC), objects_failed).labelled(labels()));
        }
        metrics
    });
    Arc::new(group)
}

pub fn get_cluster_storage_metrics(app: &'static AppState, options: MetricsGroupOpts) -> Arc<MetricsGroupV2> {
    let mut mg = MetricsGroupV2 {
        cache_interval: Duration::from_secs(60),
        metrics_group_opts: options,
        ..Default::default()
    };
    mg.register_read(app, move |ctx: Ctx| async move {
        let obj_layer = app.infra.object_layer().unwrap();

        // Fetch disk space info, ignore errors
        let mut metrics: Vec<MetricV2> = Vec::with_capacity(10);
        let storage_info = obj_layer.storage_info(&ctx, true).await;
        let (online_drives, offline_drives) = get_online_offline_disks_stats(&storage_info.disks);
        let total_drives = online_drives.merge(&offline_drives);

        metrics.push(MetricV2::of(get_cluster_capacity_total_bytes_md(), get_total_capacity(&storage_info.disks) as f64));

        metrics.push(MetricV2::of(get_cluster_capacity_free_bytes_md(), get_total_capacity_free(&storage_info.disks) as f64));

        metrics.push(MetricV2::of(get_cluster_capacity_usage_bytes_md(), get_total_usable_capacity(&storage_info.disks, &storage_info) as f64));

        metrics.push(MetricV2::of(get_cluster_capacity_usage_free_bytes_md(), get_total_usable_capacity_free(&storage_info.disks, &storage_info) as f64));

        metrics.push(MetricV2::of(get_cluster_drives_offline_total_md(), offline_drives.sum() as f64));

        metrics.push(MetricV2::of(get_cluster_drives_online_total_md(), online_drives.sum() as f64));

        metrics.push(MetricV2::of(get_cluster_drives_total_md(), total_drives.sum() as f64));
        metrics
    });
    Arc::new(mg)
}

pub fn get_kms_node_metrics(app: &'static AppState, options: MetricsGroupOpts) -> Arc<MetricsGroupV2> {
    let host = app.host_ports();
    let mut mg = MetricsGroupV2 {
        cache_interval: Duration::from_secs(10),
        metrics_group_opts: options,
        ..Default::default()
    };

    mg.register_read(app, move |_ctx: Ctx| async move {
        let desc = MetricDescription::new(CLUSTER_METRIC_NAMESPACE.get().into(), KMS_SUBSYSTEM, KMS_ONLINE, "Reports whether the KMS is online (1) or offline (0)".to_string(), GAUGE_METRIC);
        let kms = host.kms.kms().unwrap();
        // The KMS answers its metrics from its own counters: a KMS that answers is online.
        let online = kms.metrics().await.is_ok();
        vec![MetricV2::of(desc, f64::from(u8::from(online)))]
    });
    Arc::new(mg)
}

pub fn get_webhook_metrics(app: &'static AppState) -> Arc<MetricsGroupV2> {
    let mut group = MetricsGroupV2 {
        cache_interval: Duration::from_secs(10),
        ..Default::default()
    };
    group.register_read(app, move |ctx: Ctx| async move {
        let mut targets = logger::system_targets();
        targets.extend(logger::audit_targets());
        let mut metrics: Vec<MetricV2> = Vec::with_capacity(targets.len() * 4);
        for target in targets.iter() {
            let stats = target.stats();
            let samples = [
                (MetricDescription::new(CLUSTER_METRIC_NAMESPACE.get().into(), WEBHOOK_SUBSYSTEM, WEBHOOK_ONLINE, "Is the webhook online?", GAUGE_METRIC), if target.is_online(&ctx) { 1.0 } else { 0.0 }),
                (MetricDescription::new(CLUSTER_METRIC_NAMESPACE.get().into(), WEBHOOK_SUBSYSTEM, Cow::Borrowed(WEBHOOK_QUEUE_LENGTH), "Webhook queue length", GAUGE_METRIC), stats.queue_length as f64),
                (MetricDescription::new(CLUSTER_METRIC_NAMESPACE.get().into(), WEBHOOK_SUBSYSTEM, Cow::Borrowed(WEBHOOK_TOTAL_MESSAGES), "Total number of messages sent to this target", COUNTER_METRIC), stats.total_messages as f64),
                (MetricDescription::new(CLUSTER_METRIC_NAMESPACE.get().into(), WEBHOOK_SUBSYSTEM, Cow::Borrowed(WEBHOOK_FAILED_MESSAGES), "Number of messages that failed to send", COUNTER_METRIC), stats.failed_messages as f64),
            ];
            metrics.extend(samples.into_iter().map(|(description, value)| MetricV2::of(description, value).labelled([("name", target.string()), ("endpoint", target.endpoint())])));
        }
        metrics
    });
    Arc::new(group)
}

pub fn get_kms_metrics(app: &'static AppState, options: MetricsGroupOpts) -> Arc<MetricsGroupV2> {
    let host = app.host_ports();
    let mut mg = MetricsGroupV2 {
        cache_interval: Duration::from_secs(10),
        metrics_group_opts: options,
        ..Default::default()
    };

    mg.register_read(app, move |_ctx: Ctx| async move {
        let mut metrics: Vec<MetricV2> = Vec::with_capacity(4);
        let kms = host.kms.kms().unwrap();
        let metric = kms.metrics().await.unwrap_or_default();
        metrics.push(MetricV2::of(MetricDescription::new(CLUSTER_METRIC_NAMESPACE.get().into(), KMS_SUBSYSTEM, KMS_REQUESTS_SUCCESS, "Number of KMS requests that succeeded".to_string(), COUNTER_METRIC), metric.req_ok as f64));
        metrics.push(MetricV2::of(MetricDescription::new(CLUSTER_METRIC_NAMESPACE.get().into(), KMS_SUBSYSTEM, KMS_REQUESTS_ERROR, "Number of KMS requests that failed due to some error. (HTTP 4xx status code)".to_string(), COUNTER_METRIC), metric.req_err as f64));
        metrics.push(MetricV2::of(MetricDescription::new(CLUSTER_METRIC_NAMESPACE.get().into(), KMS_SUBSYSTEM, KMS_REQUESTS_FAIL, "Number of KMS requests that failed due to some internal failure. (HTTP 5xx status code)".to_string(), COUNTER_METRIC), metric.req_fail as f64));
        metrics
    });
    Arc::new(mg)
}

/// Keeps the sample when it is valid; with the debug log on, one that is not is reported.
pub(super) fn keep_valid_sample(sample: prom::Sample, label_values: &[String], debug_log: bool, out: &mut Vec<prom::Sample>) {
    match sample.validate() {
        Err(error) if debug_log => {
            bug_log_if(&GLOBAL_CONTEXT, anyhow!("unable to validate prometheus metric ({error}) {label_values:?}"), &[]);
        }
        Err(_) => {}
        Ok(()) => out.push(sample),
    }
}

// collectMetric converts a v2 metric into const samples (one per histogram bucket for histograms).
pub fn collect_metric(metric: MetricV2, labels: Vec<String>, values: Vec<String>, out: &mut Vec<prom::Sample>) {
    collect_metric_logging(*SERVER_DEBUG_LOG, metric, labels, values, out);
}
