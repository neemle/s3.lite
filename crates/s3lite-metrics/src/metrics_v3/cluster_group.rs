use crate::{
    load_cluster_config_metrics, load_cluster_erasure_set_metrics, load_logger_webhook_metrics,
};
use s3lite_promkit as prom;
use std::sync::Arc;
use s3lite_service_core::cmd::{
    AppState, CollectorPath, MetricValues, MetricsCache, MetricsGroup,
};
use std::collections::HashMap;
use crate::{
    AUDIT_COLLECTOR_PATH, AUDIT_FAILED_MESSAGES_MD, AUDIT_TARGET_QUEUE_LENGTH_MD,
    AUDIT_TOTAL_MESSAGES_MD, CLUSTER_BASE_PATH, CLUSTER_CONFIG_COLLECTOR_PATH,
    CLUSTER_ERASURE_SET_COLLECTOR_PATH, CLUSTER_IAM_COLLECTOR_PATH,
    CONFIG_RRS_PARITY_MD, CONFIG_STANDARD_PARITY_MD, ERASURE_SET_HEALING_DRIVES_COUNT_MD, ERASURE_SET_HEALTH_MD,
    ERASURE_SET_ONLINE_DRIVES_COUNT_MD, ERASURE_SET_OVERALL_HEALTH_MD,
    ERASURE_SET_OVERALL_WRITE_QUORUM_MD, ERASURE_SET_READ_HEALTH_MD, ERASURE_SET_READ_QUORUM_MD,
    ERASURE_SET_READ_TOLERANCE_MD, ERASURE_SET_WRITE_HEALTH_MD, ERASURE_SET_WRITE_QUORUM_MD,
    ERASURE_SET_WRITE_TOLERANCE_MD,
    ILM_COLLECTOR_PATH, ILM_EXPIRY_INCOMPLETE_TOTAL_MD, ILM_EXPIRY_PENDING_TASKS_MD,
    ILM_TRANSITION_ACTIVE_TASKS_MD, ILM_TRANSITION_MISSED_IMMEDIATE_TASKS_MD,
    ILM_TRANSITION_PENDING_TASKS_MD, ILM_VERSIONS_SCANNED_MD, LAST_SYNC_DURATION_MILLIS_MD, LOGGER_WEBHOOK_COLLECTOR_PATH, MetricsV3Collection, NOTIFICATION_COLLECTOR_PATH,
    NOTIFICATION_CURRENT_SEND_IN_PROGRESS_MD, NOTIFICATION_EVENTS_ERRORS_TOTAL_MD,
    NOTIFICATION_EVENTS_SENT_TOTAL_MD, NOTIFICATION_EVENTS_SKIPPED_TOTAL_MD,
    PLUGIN_AUTHN_SERVICE_FAILED_REQUESTS_MINUTE_MD, PLUGIN_AUTHN_SERVICE_LAST_FAIL_SECONDS_MD,
    PLUGIN_AUTHN_SERVICE_LAST_SUCC_SECONDS_MD, PLUGIN_AUTHN_SERVICE_SUCC_AVG_RTT_MS_MINUTE_MD,
    PLUGIN_AUTHN_SERVICE_SUCC_MAX_RTT_MS_MINUTE_MD, PLUGIN_AUTHN_SERVICE_TOTAL_REQUESTS_MINUTE_MD, REPLICATION_AVERAGE_ACTIVE_WORKERS_MD,
    REPLICATION_AVERAGE_DATA_TRANSFER_RATE_MD, REPLICATION_AVERAGE_QUEUED_BYTES_MD,
    REPLICATION_AVERAGE_QUEUED_COUNT_MD, REPLICATION_COLLECTOR_PATH,
    REPLICATION_CURRENT_ACTIVE_WORKERS_MD, REPLICATION_CURRENT_DATA_TRANSFER_RATE_MD,
    REPLICATION_LAST_MINUTE_QUEUED_BYTES_MD, REPLICATION_LAST_MINUTE_QUEUED_COUNT_MD,
    REPLICATION_MAX_ACTIVE_WORKERS_MD, REPLICATION_MAX_DATA_TRANSFER_RATE_MD,
    REPLICATION_MAX_QUEUED_BYTES_MD, REPLICATION_MAX_QUEUED_COUNT_MD,
    REPLICATION_MRF_DROPPED_BYTES_MD, REPLICATION_MRF_DROPPED_OPERATIONS_MD,
    REPLICATION_RECENT_BACKLOG_COUNT_MD, REVOCATION_HEAL_DURATION_MILLIS_MD,
    REVOCATION_HEAL_FAILURES_MD, REVOCATION_HEAL_LAST_SUCCESS_MD, REVOCATION_RECORDS_MD,
    SCANNER_BUCKET_SCANS_FINISHED_MD, SCANNER_BUCKET_SCANS_STARTED_MD, SCANNER_COLLECTOR_PATH,
    SCANNER_DIRECTORIES_SCANNED_MD, SCANNER_LAST_ACTIVITY_SECONDS_MD, SCANNER_OBJECTS_SCANNED_MD,
    SCANNER_VERSIONS_SCANNED_MD, SERVER_NAME, SINCE_LAST_SYNC_MILLIS_MD, SYNC_FAILURES_MD,
    SYNC_SUCCESSES_MD, WEBHOOK_FAILED_MESSAGES_MD,
    WEBHOOK_QUEUE_LENGTH_MD, WEBHOOK_TOTAL_MESSAGES_MD, load_audit_metrics, load_cluster_iam_metrics,
    load_cluster_notification_metrics, load_cluster_replication_metrics,
    load_cluster_scanner_metrics, load_ilm_metrics,
    new_metrics_cache, new_metrics_group,
};
use s3lite_ctx::Ctx;
use crate::metrics_v3::group_api::{api_requests_group, bucket_api_group, bucket_replication_group};
use crate::metrics_v3::group_system::{cluster_health_group, cluster_usage_buckets_group, cluster_usage_objects_group, system_cpu_group, system_drive_group, system_memory_group, system_network_internode_group, system_process_group};

fn cluster_erasure_set_group() -> MetricsGroup {
    new_metrics_group(
        CLUSTER_ERASURE_SET_COLLECTOR_PATH,
        vec![
            ERASURE_SET_OVERALL_WRITE_QUORUM_MD.clone(),
            ERASURE_SET_OVERALL_HEALTH_MD.clone(),
            ERASURE_SET_READ_QUORUM_MD.clone(),
            ERASURE_SET_WRITE_QUORUM_MD.clone(),
            ERASURE_SET_ONLINE_DRIVES_COUNT_MD.clone(),
            ERASURE_SET_HEALING_DRIVES_COUNT_MD.clone(),
            ERASURE_SET_HEALTH_MD.clone(),
            ERASURE_SET_READ_TOLERANCE_MD.clone(),
            ERASURE_SET_WRITE_TOLERANCE_MD.clone(),
            ERASURE_SET_READ_HEALTH_MD.clone(),
            ERASURE_SET_WRITE_HEALTH_MD.clone(),
        ],
        Arc::new(load_cluster_erasure_set_metrics),
    )
}

fn cluster_notification_group(app: &'static AppState) -> MetricsGroup {
    new_metrics_group(
        NOTIFICATION_COLLECTOR_PATH,
        vec![
            NOTIFICATION_CURRENT_SEND_IN_PROGRESS_MD.clone(),
            NOTIFICATION_EVENTS_ERRORS_TOTAL_MD.clone(),
            NOTIFICATION_EVENTS_SENT_TOTAL_MD.clone(),
            NOTIFICATION_EVENTS_SKIPPED_TOTAL_MD.clone(),
        ],
        Arc::new(move |ctx: &Ctx, metrics: &mut MetricValues, cache: &MetricsCache| load_cluster_notification_metrics(&app.notify, ctx, metrics, cache)),
    )
}

fn cluster_iam_group(app: &'static AppState) -> MetricsGroup {
    new_metrics_group(
        CLUSTER_IAM_COLLECTOR_PATH,
        vec![
            LAST_SYNC_DURATION_MILLIS_MD.clone(),
            PLUGIN_AUTHN_SERVICE_FAILED_REQUESTS_MINUTE_MD.clone(),
            PLUGIN_AUTHN_SERVICE_LAST_FAIL_SECONDS_MD.clone(),
            PLUGIN_AUTHN_SERVICE_LAST_SUCC_SECONDS_MD.clone(),
            PLUGIN_AUTHN_SERVICE_SUCC_AVG_RTT_MS_MINUTE_MD.clone(),
            PLUGIN_AUTHN_SERVICE_SUCC_MAX_RTT_MS_MINUTE_MD.clone(),
            PLUGIN_AUTHN_SERVICE_TOTAL_REQUESTS_MINUTE_MD.clone(),
            SINCE_LAST_SYNC_MILLIS_MD.clone(),
            SYNC_FAILURES_MD.clone(),
            SYNC_SUCCESSES_MD.clone(),
            REVOCATION_RECORDS_MD.clone(),
            REVOCATION_HEAL_FAILURES_MD.clone(),
            REVOCATION_HEAL_DURATION_MILLIS_MD.clone(),
            REVOCATION_HEAL_LAST_SUCCESS_MD.clone(),
        ],
        Arc::new(move |ctx: &Ctx, metrics: &mut MetricValues, cache: &MetricsCache| load_cluster_iam_metrics(&app.iam, &app.repl, ctx, metrics, cache)),
    )
}

fn cluster_replication_group(app: &'static AppState) -> MetricsGroup {
    new_metrics_group(
        REPLICATION_COLLECTOR_PATH,
        vec![
            REPLICATION_AVERAGE_ACTIVE_WORKERS_MD.clone(),
            REPLICATION_AVERAGE_QUEUED_BYTES_MD.clone(),
            REPLICATION_AVERAGE_QUEUED_COUNT_MD.clone(),
            REPLICATION_AVERAGE_DATA_TRANSFER_RATE_MD.clone(),
            REPLICATION_CURRENT_ACTIVE_WORKERS_MD.clone(),
            REPLICATION_CURRENT_DATA_TRANSFER_RATE_MD.clone(),
            REPLICATION_LAST_MINUTE_QUEUED_BYTES_MD.clone(),
            REPLICATION_LAST_MINUTE_QUEUED_COUNT_MD.clone(),
            REPLICATION_MAX_ACTIVE_WORKERS_MD.clone(),
            REPLICATION_MAX_QUEUED_BYTES_MD.clone(),
            REPLICATION_MAX_QUEUED_COUNT_MD.clone(),
            REPLICATION_MAX_DATA_TRANSFER_RATE_MD.clone(),
            REPLICATION_RECENT_BACKLOG_COUNT_MD.clone(),
            REPLICATION_MRF_DROPPED_OPERATIONS_MD.clone(),
            REPLICATION_MRF_DROPPED_BYTES_MD.clone(),
        ],
        Arc::new(move |ctx: &Ctx, metrics: &mut MetricValues, cache: &MetricsCache| load_cluster_replication_metrics(&app.repl, ctx, metrics, cache)),
    )
}

fn cluster_config_group() -> MetricsGroup {
    new_metrics_group(
        CLUSTER_CONFIG_COLLECTOR_PATH,
        vec![
            CONFIG_RRS_PARITY_MD.clone(),
            CONFIG_STANDARD_PARITY_MD.clone(),
        ],
        Arc::new(load_cluster_config_metrics),
    )
}

fn scanner_group(app: &'static AppState) -> MetricsGroup {
    new_metrics_group(
        SCANNER_COLLECTOR_PATH,
        vec![
            SCANNER_BUCKET_SCANS_FINISHED_MD.clone(),
            SCANNER_BUCKET_SCANS_STARTED_MD.clone(),
            SCANNER_DIRECTORIES_SCANNED_MD.clone(),
            SCANNER_OBJECTS_SCANNED_MD.clone(),
            SCANNER_VERSIONS_SCANNED_MD.clone(),
            SCANNER_LAST_ACTIVITY_SECONDS_MD.clone(),
        ],
        Arc::new(move |ctx: &Ctx, metrics: &mut MetricValues, cache: &MetricsCache| load_cluster_scanner_metrics(&app.scanner, ctx, metrics, cache)),
    )
}

fn logger_webhook_group() -> MetricsGroup {
    new_metrics_group(
        LOGGER_WEBHOOK_COLLECTOR_PATH,
        vec![
            WEBHOOK_FAILED_MESSAGES_MD.clone(),
            WEBHOOK_QUEUE_LENGTH_MD.clone(),
            WEBHOOK_TOTAL_MESSAGES_MD.clone(),
        ],
        Arc::new(load_logger_webhook_metrics),
    )
}

fn audit_group() -> MetricsGroup {
    new_metrics_group(
        AUDIT_COLLECTOR_PATH,
        vec![
            AUDIT_FAILED_MESSAGES_MD.clone(),
            AUDIT_TARGET_QUEUE_LENGTH_MD.clone(),
            AUDIT_TOTAL_MESSAGES_MD.clone(),
        ],
        Arc::new(|ctx: &Ctx, metrics: &mut MetricValues, cache: &MetricsCache| s3lite_rt::block_on(load_audit_metrics(&ctx.to_token(), metrics, cache))),
    )
}

fn ilm_group(app: &'static AppState) -> MetricsGroup {
    new_metrics_group(
        ILM_COLLECTOR_PATH,
        vec![
            ILM_EXPIRY_PENDING_TASKS_MD.clone(),
            ILM_TRANSITION_ACTIVE_TASKS_MD.clone(),
            ILM_TRANSITION_PENDING_TASKS_MD.clone(),
            ILM_TRANSITION_MISSED_IMMEDIATE_TASKS_MD.clone(),
            ILM_VERSIONS_SCANNED_MD.clone(),
            ILM_EXPIRY_INCOMPLETE_TOTAL_MD.clone(),
        ],
        Arc::new(move |ctx: &Ctx, metrics: &mut MetricValues, cache: &MetricsCache| load_ilm_metrics(&app.ilm, &app.scanner, ctx, metrics, cache)),
    )
}

pub fn new_metric_groups(app: &'static AppState) -> MetricsV3Collection {
    // Create all metric groups.
    let all_metric_groups: Vec<MetricsGroup> = vec![
        api_requests_group(app),
        bucket_api_group(app),
        bucket_replication_group(app),
        system_network_internode_group(app),
        system_drive_group(),
        system_memory_group(),
        system_cpu_group(app),
        system_process_group(app),
        cluster_health_group(),
        cluster_usage_objects_group(),
        cluster_usage_buckets_group(app),
        cluster_erasure_set_group(),
        cluster_notification_group(app),
        cluster_iam_group(app),
        cluster_replication_group(app),
        cluster_config_group(),
        ilm_group(app),
        scanner_group(app),
        audit_group(),
        logger_webhook_group(),
    ];
    register_metric_groups(app, all_metric_groups)
}

/// One registry per collector path, with the group registered as its collector.
fn group_gatherers(groups: &[Arc<MetricsGroup>]) -> HashMap<CollectorPath, Arc<prom::Registry>> {
    groups
        .iter()
        .map(|group| {
            let registry = prom::Registry::new();
            registry.register(Box::new(prom::Shared(group.clone()))).expect("register metrics group");
            (group.collector_path, Arc::new(registry))
        })
        .collect()
}

/// Labels the groups, gives them the cache and registers one collector per group path.
fn register_metric_groups(app: &'static AppState, mut all_metric_groups: Vec<MetricsGroup>) -> MetricsV3Collection {
    let host = app.host_ports();
    // Add the serverName and poolIndex labels to all non-cluster metrics.
    //
    // Also set the cache.
    let metrics_cache = new_metrics_cache(app);
    // (Rust: groups are mutated first, then moved into Arcs so they can be shared with the registry)
    for group in all_metric_groups.iter_mut() {
        if !group.collector_path.0.starts_with(CLUSTER_BASE_PATH) {
            group.add_extra_labels(&[
                SERVER_NAME,
                &host.node.local_node_name(),
                // poolIndex, strconv.Itoa(globalLocalPoolIdx),
            ]);
        }
        group.set_cache(metrics_cache.clone());
    }
    let all_metric_groups: Vec<Arc<MetricsGroup>> = all_metric_groups.into_iter().map(Arc::new).collect();

    // Bucket metrics are special, they always include the bucket label. These
    // metrics required a list of buckets to be passed to the loader, and the list
    // of buckets is not known until the request is made. So we keep a separate
    // map for bucket metrics and handle them specially.
    let (bucket_groups, plain_groups): (Vec<_>, Vec<_>) = all_metric_groups.iter().cloned().partition(|group| group.is_bucket_metrics_group());
    let mut collector_paths: Vec<CollectorPath> = all_metric_groups.iter().map(|group| group.collector_path).collect();
    collector_paths.sort();
    MetricsV3Collection {
        mg_map: plain_groups.into_iter().map(|group| (group.collector_path, group)).collect(),
        bucket_mg_map: bucket_groups.into_iter().map(|group| (group.collector_path, group)).collect(),
        mg_gatherers: group_gatherers(&all_metric_groups),
        collector_paths,
    }
}
