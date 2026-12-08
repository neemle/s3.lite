use crate::cmd::TeleState;
use crate::cmd::{
    AppState, BUCKETS_SUBSYSTEM, BUCKET_METRIC_NAMESPACE,
    CAPACITY_RAW_SUBSYSTEM, CAPACITY_USABLE_SUBSYSTEM, CLUSTER_METRIC_NAMESPACE, COUNTER_METRIC, CURR_LINK_LATENCY, DELETE_MARKER_TOTAL, DRIVE_SUBSYSTEM, FREE_BYTES, FREE_INODES, GAUGE_METRIC, HISTOGRAM_METRIC, LAST_ACTIVITY_TIME, LATENCY_MICRO_SEC,
    LINK_ONLINE, MetricDescription, MetricsGroupOpts, MetricsGroupV2,
    NODE_METRIC_NAMESPACE, OBJECTS_SUBSYSTEM, OBJECT_TOTAL,
    OFFLINE_TOTAL, ONLINE_TOTAL, QUOTA_SUBSYSTEM,
    RECEIVED_BYTES, REPLICATION_SUBSYSTEM, SENT_BYTES,
    SIZE_DISTRIBUTION, SRV_METRIC_NAMESPACE, STORAGE_CLASS_SUBSYSTEM,
    TOTAL_BYTES, TOTAL_METRIC, TRAFFIC_SUBSYSTEM,
    USAGE_SUBSYSTEM, USED_BYTES, VERSION_DISTRIBUTION, VERSION_TOTAL, get_batch_jobs_metrics, get_bucket_ttfb_metric, get_bucket_usage_metrics,
    get_cluster_health_metrics, get_cluster_storage_metrics,
    get_cluster_tier_metrics, get_cluster_usage_metrics, get_dist_lock_metrics, get_runtime_task_metrics, get_http_metrics, get_iam_node_metrics, get_ilm_node_metrics,
    get_kms_metrics, get_kms_node_metrics, get_local_storage_metrics, get_network_metrics,
    get_node_health_metrics,
    get_notification_metrics, get_replication_node_metrics, get_replication_site_metrics, get_s3_ttfb_metric,
    get_scanner_node_metrics, get_srv_healing_metrics, get_srv_proc_metrics,
    get_srv_version_metrics, get_tier_metrics, get_webhook_metrics,
    new_srv_bucket_collector, new_srv_cluster_collector, new_srv_collector_node,
};
use std::sync::Arc;
use std::time::SystemTime;
use std::borrow::Cow;

// github.com/prometheus/client_golang/prometheus
 // github.com/prometheus/client_model/go
 // github.com/prometheus/common/expfmt
 // github.com/prometheus/procfs

//go:generate msgp -file=$GOFILE -unexported -io=false



/// The groups of the metrics that are served for the whole cluster.
fn cluster_metrics_groups(app: &'static AppState) -> Vec<Arc<MetricsGroupV2>> {
    vec![
        get_node_health_metrics(app, MetricsGroupOpts { depend_global_notification_sys: true, ..Default::default() }),
        get_cluster_storage_metrics(app, MetricsGroupOpts { depend_global_object_api: true, ..Default::default() }),
        get_cluster_tier_metrics(app, MetricsGroupOpts { depend_global_object_api: true, ..Default::default() }),
        get_cluster_usage_metrics(app, MetricsGroupOpts { depend_global_object_api: true, ..Default::default() }),
        get_kms_metrics(app, MetricsGroupOpts { depend_global_object_api: true, depend_global_kms: true, ..Default::default() }),
        get_cluster_health_metrics(app, MetricsGroupOpts { depend_global_object_api: true, ..Default::default() }),
        get_iam_node_metrics(app, MetricsGroupOpts { depend_global_auth_n_plugin: true, depend_global_iam_sys: true, ..Default::default() }),
        get_replication_site_metrics(app, MetricsGroupOpts { depend_global_site_replication_sys: true, ..Default::default() }),
        get_batch_jobs_metrics(app, MetricsGroupOpts { depend_global_object_api: true, ..Default::default() }),
    ]
}

/// The groups of the metrics that peers answer to each other.
fn peer_metrics_groups(app: &'static AppState) -> Vec<Arc<MetricsGroupV2>> {
    vec![
        get_runtime_task_metrics(app),
        get_http_metrics(app, MetricsGroupOpts::default()),
        get_notification_metrics(app, MetricsGroupOpts::default()),
        get_srv_proc_metrics(app),
        get_srv_version_metrics(app),
        get_network_metrics(app),
        get_s3_ttfb_metric(app),
        get_ilm_node_metrics(app),
        get_scanner_node_metrics(app),
        get_iam_node_metrics(app, MetricsGroupOpts { depend_global_auth_n_plugin: true, depend_global_iam_sys: true, ..Default::default() }),
        get_kms_node_metrics(app, MetricsGroupOpts { depend_global_object_api: true, depend_global_kms: true, ..Default::default() }),
        get_srv_healing_metrics(app, MetricsGroupOpts { depend_global_background_heal_state: true, ..Default::default() }),
        get_webhook_metrics(app),
        get_tier_metrics(app),
    ]
}

/// The groups of the metrics of this node.
fn node_metrics_groups(app: &'static AppState) -> Vec<Arc<MetricsGroupV2>> {
    vec![
        get_node_health_metrics(app, MetricsGroupOpts { depend_global_notification_sys: true, ..Default::default() }),
        get_http_metrics(app, MetricsGroupOpts::default()),
        get_network_metrics(app),
        get_srv_version_metrics(app),
        get_s3_ttfb_metric(app),
        get_tier_metrics(app),
        get_notification_metrics(app, MetricsGroupOpts::default()),
        get_dist_lock_metrics(app, MetricsGroupOpts { depend_global_is_dist_erasure: true, depend_global_lock_server: true, ..Default::default() }),
        get_iam_node_metrics(app, MetricsGroupOpts { depend_global_auth_n_plugin: true, depend_global_iam_sys: true, ..Default::default() }),
        get_local_storage_metrics(app, MetricsGroupOpts { depend_global_object_api: true, ..Default::default() }),
        get_replication_node_metrics(app, MetricsGroupOpts { depend_global_object_api: true, depend_bucket_target_sys: true, ..Default::default() }),
    ]
}

/// The groups of the metrics of the buckets.
fn bucket_metrics_groups(app: &'static AppState) -> Vec<Arc<MetricsGroupV2>> {
    vec![
        get_bucket_usage_metrics(app, MetricsGroupOpts { depend_global_object_api: true, ..Default::default() }),
        get_http_metrics(app, MetricsGroupOpts { bucket_only: true, ..Default::default() }),
        get_bucket_ttfb_metric(app),
    ]
}

// Go: func init()
pub fn init_metrics_v2(app: &'static AppState) {
    let tele: &'static TeleState = &app.tele;
    let cluster_groups = cluster_metrics_groups(app);
    *tele.peer_metrics_groups.write() = peer_metrics_groups(app);
    let all_metrics_groups: Vec<Arc<MetricsGroupV2>> = cluster_groups.into_iter().chain(tele.peer_metrics_groups.read().iter().cloned()).collect();

    *tele.bucket_peer_metrics_groups.write() = vec![
        get_http_metrics(app, MetricsGroupOpts { bucket_only: true, ..Default::default() }),
        get_bucket_ttfb_metric(app),
    ];

    *tele.node_collector.write() = Some(new_srv_collector_node(app, node_metrics_groups(app)));
    *tele.cluster_collector.write() = Some(new_srv_cluster_collector(app, all_metrics_groups));
    *tele.bucket_collector.write() = Some(new_srv_bucket_collector(app, bucket_metrics_groups(app)));
}

// timeSinceNanos - helper for float64(time.Since(t)) (nanoseconds as float).
pub fn time_since_nanos(time: impl Into<SystemTime>) -> f64 {
    let time: SystemTime = time.into();
    time.elapsed().unwrap_or_default().as_nanos() as f64
}

pub fn get_cluster_buckets_total_md() -> MetricDescription {
    MetricDescription::new(CLUSTER_METRIC_NAMESPACE.get().into(), BUCKETS_SUBSYSTEM, TOTAL_METRIC, "Total number of buckets in the cluster".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_capacity_total_bytes_md() -> MetricDescription {
    MetricDescription::new(CLUSTER_METRIC_NAMESPACE.get().into(), CAPACITY_RAW_SUBSYSTEM, TOTAL_BYTES, "Total capacity online in the cluster".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_capacity_free_bytes_md() -> MetricDescription {
    MetricDescription::new(CLUSTER_METRIC_NAMESPACE.get().into(), CAPACITY_RAW_SUBSYSTEM, FREE_BYTES, "Total free capacity online in the cluster".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_capacity_usage_bytes_md() -> MetricDescription {
    MetricDescription::new(CLUSTER_METRIC_NAMESPACE.get().into(), CAPACITY_USABLE_SUBSYSTEM, TOTAL_BYTES, "Total usable capacity online in the cluster".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_capacity_usage_free_bytes_md() -> MetricDescription {
    MetricDescription::new(CLUSTER_METRIC_NAMESPACE.get().into(), CAPACITY_USABLE_SUBSYSTEM, FREE_BYTES, "Total free usable capacity online in the cluster".to_string(), GAUGE_METRIC)
}

pub fn get_node_drive_api_latency_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), DRIVE_SUBSYSTEM, LATENCY_MICRO_SEC, "Average last minute latency in µs for drive API storage operations".to_string(), GAUGE_METRIC)
}

pub fn get_node_drive_used_bytes_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), DRIVE_SUBSYSTEM, USED_BYTES, "Total storage used on a drive".to_string(), GAUGE_METRIC)
}

pub fn get_node_drive_timeout_errors_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), DRIVE_SUBSYSTEM, Cow::Borrowed("errors_timeout"), "Total number of drive timeout errors since server uptime".to_string(), COUNTER_METRIC)
}

pub fn get_node_drive_io_errors_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), DRIVE_SUBSYSTEM, Cow::Borrowed("errors_ioerror"), "Total number of drive I/O errors since server uptime".to_string(), COUNTER_METRIC)
}

pub fn get_node_drive_availability_errors_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), DRIVE_SUBSYSTEM, Cow::Borrowed("errors_availability"), "Total number of drive I/O errors, timeouts since server uptime".to_string(), COUNTER_METRIC)
}

pub fn get_node_drive_waiting_iomd() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), DRIVE_SUBSYSTEM, Cow::Borrowed("io_waiting"), "Total number I/O operations waiting on drive".to_string(), COUNTER_METRIC)
}

pub fn get_node_drive_free_bytes_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), DRIVE_SUBSYSTEM, FREE_BYTES, "Total storage available on a drive".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_drives_offline_total_md() -> MetricDescription {
    MetricDescription::new(CLUSTER_METRIC_NAMESPACE.get().into(), DRIVE_SUBSYSTEM, OFFLINE_TOTAL, "Total drives offline in this cluster".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_drives_online_total_md() -> MetricDescription {
    MetricDescription::new(CLUSTER_METRIC_NAMESPACE.get().into(), DRIVE_SUBSYSTEM, ONLINE_TOTAL, "Total drives online in this cluster".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_drives_total_md() -> MetricDescription {
    MetricDescription::new(CLUSTER_METRIC_NAMESPACE.get().into(), DRIVE_SUBSYSTEM, TOTAL_METRIC, "Total drives in this cluster".to_string(), GAUGE_METRIC)
}

pub fn get_node_drives_offline_total_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), DRIVE_SUBSYSTEM, OFFLINE_TOTAL, "Total drives offline in this node".to_string(), GAUGE_METRIC)
}

pub fn get_node_drives_online_total_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), DRIVE_SUBSYSTEM, ONLINE_TOTAL, "Total drives online in this node".to_string(), GAUGE_METRIC)
}

pub fn get_node_drives_total_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), DRIVE_SUBSYSTEM, TOTAL_METRIC, "Total drives in this node".to_string(), GAUGE_METRIC)
}

pub fn get_node_standard_parity_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), STORAGE_CLASS_SUBSYSTEM, Cow::Borrowed("standard_parity"), "standard storage class parity".to_string(), GAUGE_METRIC)
}

pub fn get_node_rrs_parity_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), STORAGE_CLASS_SUBSYSTEM, Cow::Borrowed("rrs_parity"), "reduced redundancy storage class parity".to_string(), GAUGE_METRIC)
}

pub fn get_node_drives_free_inodes_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), DRIVE_SUBSYSTEM, FREE_INODES, "Free inodes on a drive".to_string(), GAUGE_METRIC)
}

pub fn get_node_drive_total_bytes_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), DRIVE_SUBSYSTEM, TOTAL_BYTES, "Total storage on a drive".to_string(), GAUGE_METRIC)
}

pub fn get_usage_last_scan_activity_md() -> MetricDescription {
    MetricDescription::new(SRV_METRIC_NAMESPACE.get().into(), USAGE_SUBSYSTEM, LAST_ACTIVITY_TIME, "Time elapsed (in nano seconds) since last scan activity".to_string(), GAUGE_METRIC)
}

pub fn get_bucket_usage_last_scan_activity_md() -> MetricDescription {
    MetricDescription::new(BUCKET_METRIC_NAMESPACE.get().into(), USAGE_SUBSYSTEM, LAST_ACTIVITY_TIME, "Time elapsed (in nano seconds) since last scan activity".to_string(), GAUGE_METRIC)
}

pub fn get_bucket_usage_quota_total_bytes_md() -> MetricDescription {
    MetricDescription::new(BUCKET_METRIC_NAMESPACE.get().into(), QUOTA_SUBSYSTEM, TOTAL_BYTES, "Total bucket quota size in bytes".to_string(), GAUGE_METRIC)
}

pub fn get_bucket_traffic_received_bytes() -> MetricDescription {
    MetricDescription::new(BUCKET_METRIC_NAMESPACE.get().into(), TRAFFIC_SUBSYSTEM, RECEIVED_BYTES, "Total number of S3 bytes received for this bucket".to_string(), GAUGE_METRIC)
}

pub fn get_bucket_traffic_sent_bytes() -> MetricDescription {
    MetricDescription::new(BUCKET_METRIC_NAMESPACE.get().into(), TRAFFIC_SUBSYSTEM, SENT_BYTES, "Total number of S3 bytes sent for this bucket".to_string(), GAUGE_METRIC)
}

pub fn get_bucket_usage_total_bytes_md() -> MetricDescription {
    MetricDescription::new(BUCKET_METRIC_NAMESPACE.get().into(), USAGE_SUBSYSTEM, TOTAL_BYTES, "Total bucket size in bytes".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_usage_total_bytes_md() -> MetricDescription {
    MetricDescription::new(CLUSTER_METRIC_NAMESPACE.get().into(), USAGE_SUBSYSTEM, TOTAL_BYTES, "Total cluster usage in bytes".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_usage_objects_total_md() -> MetricDescription {
    MetricDescription::new(CLUSTER_METRIC_NAMESPACE.get().into(), USAGE_SUBSYSTEM, OBJECT_TOTAL, "Total number of objects in a cluster".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_usage_versions_total_md() -> MetricDescription {
    MetricDescription::new(CLUSTER_METRIC_NAMESPACE.get().into(), USAGE_SUBSYSTEM, VERSION_TOTAL, "Total number of versions (includes delete marker) in a cluster".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_usage_delete_markers_total_md() -> MetricDescription {
    MetricDescription::new(CLUSTER_METRIC_NAMESPACE.get().into(), USAGE_SUBSYSTEM, DELETE_MARKER_TOTAL, "Total number of delete markers in a cluster".to_string(), GAUGE_METRIC)
}

pub fn get_bucket_usage_objects_total_md() -> MetricDescription {
    MetricDescription::new(BUCKET_METRIC_NAMESPACE.get().into(), USAGE_SUBSYSTEM, OBJECT_TOTAL, "Total number of objects".to_string(), GAUGE_METRIC)
}

pub fn get_bucket_usage_versions_total_md() -> MetricDescription {
    MetricDescription::new(BUCKET_METRIC_NAMESPACE.get().into(), USAGE_SUBSYSTEM, VERSION_TOTAL, "Total number of versions (includes delete marker)".to_string(), GAUGE_METRIC)
}

pub fn get_bucket_usage_delete_markers_total_md() -> MetricDescription {
    MetricDescription::new(BUCKET_METRIC_NAMESPACE.get().into(), USAGE_SUBSYSTEM, DELETE_MARKER_TOTAL, "Total number of delete markers".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_object_distribution_md() -> MetricDescription {
    MetricDescription::new(CLUSTER_METRIC_NAMESPACE.get().into(), OBJECTS_SUBSYSTEM, SIZE_DISTRIBUTION, "Distribution of object sizes across a cluster".to_string(), HISTOGRAM_METRIC)
}

pub fn get_cluster_object_versions_md() -> MetricDescription {
    MetricDescription::new(CLUSTER_METRIC_NAMESPACE.get().into(), OBJECTS_SUBSYSTEM, VERSION_DISTRIBUTION, "Distribution of object versions across a cluster".to_string(), HISTOGRAM_METRIC)
}

pub fn get_cluster_rep_link_latency_curr_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), REPLICATION_SUBSYSTEM, CURR_LINK_LATENCY, "Replication current link latency in milliseconds".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_rep_link_online_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), REPLICATION_SUBSYSTEM, LINK_ONLINE, "Reports whether replication link is online (1) or offline(0)".to_string(), GAUGE_METRIC)
}
