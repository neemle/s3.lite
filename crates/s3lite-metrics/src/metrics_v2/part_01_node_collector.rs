use s3lite_service_core::cmd::tele;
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
use crate::cmd::MetricName;
use crate::cmd::MetricNamespace;
use crate::cmd::MetricSubsystem;
use crate::cmd::MetricTypeV2;
use crate::cmd::MetricsGroupOpts;
use crate::cmd::MetricsGroupV2;
use std::time::SystemTime;
use crate::cmd::get_batch_jobs_metrics;
use crate::cmd::get_bucket_ttfb_metric;
use crate::cmd::get_bucket_usage_metrics;
use crate::cmd::get_cluster_health_metrics;
use crate::cmd::get_cluster_storage_metrics;
use crate::cmd::get_cluster_tier_metrics;
use crate::cmd::get_cluster_usage_metrics;
use crate::cmd::get_dist_lock_metrics;
use crate::cmd::get_go_metrics;
use crate::cmd::get_http_metrics;
use crate::cmd::get_iam_node_metrics;
use crate::cmd::get_ilm_node_metrics;
use crate::cmd::get_kms_metrics;
use crate::cmd::get_kms_node_metrics;
use crate::cmd::get_local_storage_metrics;
use crate::cmd::get_network_metrics;
use crate::cmd::get_node_health_metrics;
use crate::cmd::get_notification_metrics;
use crate::cmd::get_replication_node_metrics;
use crate::cmd::get_replication_site_metrics;
use crate::cmd::get_s3_ttfb_metric;
use crate::cmd::get_scanner_node_metrics;
use crate::cmd::get_srv_healing_metrics;
use crate::cmd::get_srv_proc_metrics;
use crate::cmd::get_srv_version_metrics;
use crate::cmd::get_tier_metrics;
use crate::cmd::get_webhook_metrics;
use crate::cmd::new_srv_bucket_collector;
use crate::cmd::new_srv_cluster_collector;
use crate::cmd::new_srv_collector_node;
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
        get_go_metrics(app),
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



pub const BUCKET_METRIC_NAMESPACE: MetricNamespace = Cow::Borrowed("minio_bucket");
pub const CLUSTER_METRIC_NAMESPACE: MetricNamespace = Cow::Borrowed("minio_cluster");
pub const HEAL_METRIC_NAMESPACE: MetricNamespace = Cow::Borrowed("minio_heal");
pub const INTER_NODE_METRIC_NAMESPACE: MetricNamespace = Cow::Borrowed("minio_inter_node");
pub const SRV_METRIC_NAMESPACE: MetricNamespace = Cow::Borrowed("minio");
pub const S3_METRIC_NAMESPACE: MetricNamespace = Cow::Borrowed("minio_s3");

pub const CAPACITY_RAW_SUBSYSTEM: MetricSubsystem = Cow::Borrowed("capacity_raw");
pub const CAPACITY_USABLE_SUBSYSTEM: MetricSubsystem = Cow::Borrowed("capacity_usable");
pub const STORAGE_CLASS_SUBSYSTEM: MetricSubsystem = Cow::Borrowed("storage_class");
pub const FILE_DESCRIPTOR_SUBSYSTEM: MetricSubsystem = Cow::Borrowed("file_descriptor");
pub const GO_ROUTINES: MetricSubsystem = Cow::Borrowed("go_routine");
pub const IO_SUBSYSTEM: MetricSubsystem = Cow::Borrowed("io");
pub const NODES_SUBSYSTEM: MetricSubsystem = Cow::Borrowed("nodes");
pub const OBJECTS_SUBSYSTEM: MetricSubsystem = Cow::Borrowed("objects");
pub const BUCKETS_SUBSYSTEM: MetricSubsystem = Cow::Borrowed("bucket");
pub const PROCESS_SUBSYSTEM: MetricSubsystem = Cow::Borrowed("process");
pub const REQUESTS_SUBSYSTEM: MetricSubsystem = Cow::Borrowed("requests");
pub const REQUESTS_REJECTED_SUBSYSTEM: MetricSubsystem = Cow::Borrowed("requests_rejected");
pub const TIME_SUBSYSTEM: MetricSubsystem = Cow::Borrowed("time");
pub const TTFB_SUBSYSTEM: MetricSubsystem = Cow::Borrowed("requests_ttfb");
pub const TRAFFIC_SUBSYSTEM: MetricSubsystem = Cow::Borrowed("traffic");
pub const SOFTWARE_SUBSYSTEM: MetricSubsystem = Cow::Borrowed("software");
pub const SYS_CALL_SUBSYSTEM: MetricSubsystem = Cow::Borrowed("syscall");
pub const USAGE_SUBSYSTEM: MetricSubsystem = Cow::Borrowed("usage");
pub const QUOTA_SUBSYSTEM: MetricSubsystem = Cow::Borrowed("quota");
pub const ILM_SUBSYSTEM: MetricSubsystem = Cow::Borrowed("ilm");
pub const SCANNER_SUBSYSTEM: MetricSubsystem = Cow::Borrowed("scanner");
pub const IAM_SUBSYSTEM: MetricSubsystem = Cow::Borrowed("iam");
pub const KMS_SUBSYSTEM: MetricSubsystem = Cow::Borrowed("kms");
pub const NOTIFY_SUBSYSTEM: MetricSubsystem = Cow::Borrowed("notify");
pub const AUDIT_SUBSYSTEM: MetricSubsystem = Cow::Borrowed("audit");
pub const WEBHOOK_SUBSYSTEM: MetricSubsystem = Cow::Borrowed("webhook");


pub const AUTH_TOTAL: MetricName = Cow::Borrowed("auth_total");
pub const CANCELED_TOTAL: MetricName = Cow::Borrowed("canceled_total");
pub const ERRORS_TOTAL: MetricName = Cow::Borrowed("errors_total");
pub const HEADER_TOTAL: MetricName = Cow::Borrowed("header_total");
pub const HEAL_TOTAL: MetricName = Cow::Borrowed("heal_total");
pub const INFLIGHT_TOTAL: MetricName = Cow::Borrowed("inflight_total");
pub const INVALID_TOTAL: MetricName = Cow::Borrowed("invalid_total");
pub const LIMIT_TOTAL: MetricName = Cow::Borrowed("limit_total");
pub const WAITING_TOTAL: MetricName = Cow::Borrowed("waiting_total");
pub const INCOMING_TOTAL: MetricName = Cow::Borrowed("incoming_total");
pub const OBJECT_TOTAL: MetricName = Cow::Borrowed("object_total");
pub const VERSION_TOTAL: MetricName = Cow::Borrowed("version_total");
pub const DELETE_MARKER_TOTAL: MetricName = Cow::Borrowed("deletemarker_total");
pub const OFFLINE_TOTAL: MetricName = Cow::Borrowed("offline_total");
pub const ONLINE_TOTAL: MetricName = Cow::Borrowed("online_total");
pub const OPEN_TOTAL: MetricName = Cow::Borrowed("open_total");
pub const READ_TOTAL: MetricName = Cow::Borrowed("read_total");
pub const TIMESTAMP_TOTAL: MetricName = Cow::Borrowed("timestamp_total");
pub const WRITE_TOTAL: MetricName = Cow::Borrowed("write_total");
pub const TOTAL_METRIC: MetricName = Cow::Borrowed("total");
pub const FREE_INODES: MetricName = Cow::Borrowed("free_inodes");

pub const LAST_MIN_FAILED_COUNT: MetricName = Cow::Borrowed("last_minute_failed_count");
pub const LAST_MIN_FAILED_BYTES: MetricName = Cow::Borrowed("last_minute_failed_bytes");
pub const LAST_HOUR_FAILED_COUNT: MetricName = Cow::Borrowed("last_hour_failed_count");
pub const LAST_HOUR_FAILED_BYTES: MetricName = Cow::Borrowed("last_hour_failed_bytes");
pub const TOTAL_FAILED_COUNT: MetricName = Cow::Borrowed("total_failed_count");
pub const TOTAL_FAILED_BYTES: MetricName = Cow::Borrowed("total_failed_bytes");

pub const CURR_ACTIVE_WORKERS: MetricName = Cow::Borrowed("current_active_workers");
pub const AVG_ACTIVE_WORKERS: MetricName = Cow::Borrowed("average_active_workers");
pub const MAX_ACTIVE_WORKERS: MetricName = Cow::Borrowed("max_active_workers");
pub const RECENT_BACKLOG_COUNT: MetricName = Cow::Borrowed("recent_backlog_count");
pub const CURR_IN_QUEUE_COUNT: MetricName = Cow::Borrowed("last_minute_queued_count");
pub const CURR_IN_QUEUE_BYTES: MetricName = Cow::Borrowed("last_minute_queued_bytes");
pub const RECEIVED_COUNT: MetricName = Cow::Borrowed("received_count");
pub const SENT_COUNT: MetricName = Cow::Borrowed("sent_count");
pub const CURR_TRANSFER_RATE: MetricName = Cow::Borrowed("current_transfer_rate");
pub const AVG_TRANSFER_RATE: MetricName = Cow::Borrowed("average_transfer_rate");
pub const MAX_TRANSFER_RATE: MetricName = Cow::Borrowed("max_transfer_rate");
pub const CREDENTIAL_ERRORS: MetricName = Cow::Borrowed("credential_errors");

pub const CURR_LINK_LATENCY: MetricName = Cow::Borrowed("current_link_latency_ms");
pub const AVG_LINK_LATENCY: MetricName = Cow::Borrowed("average_link_latency_ms");
pub const MAX_LINK_LATENCY: MetricName = Cow::Borrowed("max_link_latency_ms");

pub const LINK_ONLINE: MetricName = Cow::Borrowed("link_online");
pub const LINK_OFFLINE_DURATION: MetricName = Cow::Borrowed("link_offline_duration_seconds");
pub const LINK_DOWNTIME_TOTAL_DURATION: MetricName = Cow::Borrowed("link_downtime_duration_seconds");

pub const AVG_IN_QUEUE_COUNT: MetricName = Cow::Borrowed("average_queued_count");
pub const AVG_IN_QUEUE_BYTES: MetricName = Cow::Borrowed("average_queued_bytes");
pub const MAX_IN_QUEUE_COUNT: MetricName = Cow::Borrowed("max_queued_count");
pub const MAX_IN_QUEUE_BYTES: MetricName = Cow::Borrowed("max_queued_bytes");
pub const PROXIED_GET_REQUESTS_TOTAL: MetricName = Cow::Borrowed("proxied_get_requests_total");
pub const PROXIED_HEAD_REQUESTS_TOTAL: MetricName = Cow::Borrowed("proxied_head_requests_total");
pub const PROXIED_PUT_TAGGING_REQUESTS_TOTAL: MetricName = Cow::Borrowed("proxied_put_tagging_requests_total");
pub const PROXIED_GET_TAGGING_REQUESTS_TOTAL: MetricName = Cow::Borrowed("proxied_get_tagging_requests_total");
pub const PROXIED_DELETE_TAGGING_REQUESTS_TOTAL: MetricName = Cow::Borrowed("proxied_delete_tagging_requests_total");
pub const PROXIED_GET_REQUESTS_FAILURES: MetricName = Cow::Borrowed("proxied_get_requests_failures");
pub const PROXIED_HEAD_REQUESTS_FAILURES: MetricName = Cow::Borrowed("proxied_head_requests_failures");
pub const PROXIED_PUT_TAGGING_REQUEST_FAILURES: MetricName = Cow::Borrowed("proxied_put_tagging_requests_failures");
pub const PROXIED_GET_TAGGING_REQUEST_FAILURES: MetricName = Cow::Borrowed("proxied_get_tagging_requests_failures");
pub const PROXIED_DELETE_TAGGING_REQUEST_FAILURES: MetricName = Cow::Borrowed("proxied_delete_tagging_requests_failures");

pub const FREE_BYTES: MetricName = Cow::Borrowed("free_bytes");
pub const READ_BYTES: MetricName = Cow::Borrowed("read_bytes");
pub const RCHAR_BYTES: MetricName = Cow::Borrowed("rchar_bytes");
pub const RECEIVED_BYTES: MetricName = Cow::Borrowed("received_bytes");
pub const LATENCY_MILLI_SEC: MetricName = Cow::Borrowed("latency_ms");
pub const SENT_BYTES: MetricName = Cow::Borrowed("sent_bytes");
pub const TOTAL_BYTES: MetricName = Cow::Borrowed("total_bytes");
pub const USED_BYTES: MetricName = Cow::Borrowed("used_bytes");
pub const WRITE_BYTES: MetricName = Cow::Borrowed("write_bytes");
pub const WCHAR_BYTES: MetricName = Cow::Borrowed("wchar_bytes");

pub const LATENCY_MICRO_SEC: MetricName = Cow::Borrowed("latency_us");

pub const COMMIT_INFO: MetricName = Cow::Borrowed("commit_info");
pub const VERSION_INFO: MetricName = Cow::Borrowed("version_info");

// untyped string constants in Go (converted to MetricName on use)
pub const SIZE_DISTRIBUTION: MetricName = Cow::Borrowed("size_distribution");
pub const VERSION_DISTRIBUTION: MetricName = Cow::Borrowed("version_distribution");
pub const TTFB_DISTRIBUTION: MetricName = Cow::Borrowed("seconds_distribution");

pub const LAST_ACTIVITY_TIME: MetricName = Cow::Borrowed("last_activity_nano_seconds");
pub const START_TIME_METRIC: MetricName = Cow::Borrowed("starttime_seconds");
pub const UP_TIME: MetricName = Cow::Borrowed("uptime_seconds");
pub const MEMORY: MetricName = Cow::Borrowed("resident_memory_bytes");
pub const VIRTUAL_MEMORY: MetricName = Cow::Borrowed("virtual_memory_bytes");
pub const CPU_METRIC: MetricName = Cow::Borrowed("cpu_total_seconds");

pub const EXPIRY_MISSED_TASKS: MetricName = Cow::Borrowed("expiry_missed_tasks");
pub const EXPIRY_MISSED_FREE_VERSIONS: MetricName = Cow::Borrowed("expiry_missed_freeversions");
pub const EXPIRY_MISSED_TIER_JOURNAL_TASKS: MetricName = Cow::Borrowed("expiry_missed_tierjournal_tasks");
pub const EXPIRY_NUM_WORKERS: MetricName = Cow::Borrowed("expiry_num_workers");
pub const TRANSITION_MISSED_TASKS: MetricName = Cow::Borrowed("transition_missed_immediate_tasks");

pub const TRANSITIONED_BYTES: MetricName = Cow::Borrowed("transitioned_bytes");
pub const TRANSITIONED_OBJECTS: MetricName = Cow::Borrowed("transitioned_objects");
pub const TRANSITIONED_VERSIONS: MetricName = Cow::Borrowed("transitioned_versions");


pub const KMS_ONLINE: MetricName = Cow::Borrowed("online");
pub const KMS_REQUESTS_SUCCESS: MetricName = Cow::Borrowed("request_success");
pub const KMS_REQUESTS_ERROR: MetricName = Cow::Borrowed("request_error");
pub const KMS_REQUESTS_FAIL: MetricName = Cow::Borrowed("request_failure");

pub const WEBHOOK_ONLINE: MetricName = Cow::Borrowed("online");

pub const SERVER_NAME: &str = "server";


pub const HISTOGRAM_METRIC: MetricTypeV2 = Cow::Borrowed("histogramMetric");







// timeSinceNanos - helper for float64(time.Since(t)) (nanoseconds as float).
pub fn time_since_nanos(time: impl Into<SystemTime>) -> f64 {
    let time: SystemTime = time.into();
    time.elapsed().unwrap_or_default().as_nanos() as f64
}
