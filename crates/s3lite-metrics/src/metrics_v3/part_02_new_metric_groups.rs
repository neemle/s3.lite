use crate::metrics;
use crate::metrics_v3_api::{load_api_requests_ttfb_metrics, load_bucket_apittfb_metrics};
use crate::metrics_v3_cluster_config::load_cluster_config_metrics;
use crate::metrics_v3_cluster_erasure_set::load_cluster_erasure_set_metrics;
use crate::metrics_v3_cluster_health::{
    load_cluster_health_capacity_metrics, load_cluster_health_drive_metrics,
    load_cluster_health_node_metrics,
};
use crate::metrics_v3_cluster_usage::load_cluster_usage_object_metrics;
use crate::metrics_v3_logger_webhook::load_logger_webhook_metrics;
use crate::metrics_v3_system_drive::load_drive_metrics;
use s3lite_ports::hubs::iam::groups;
use s3lite_service_core::cmd::{buckets, host, load_memory_metrics, tele};
use s3lite_xl_storage::host::XlStorageHost;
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
use crate::API_REJECTED_AUTH_TOTAL_MD;
use crate::API_REJECTED_HEADER_TOTAL_MD;
use crate::API_REJECTED_INVALID_TOTAL_MD;
use crate::API_REJECTED_TIMESTAMP_TOTAL_MD;
use crate::API_REQUESTS4XX_ERRORS_TOTAL_MD;
use crate::API_REQUESTS5XX_ERRORS_TOTAL_MD;
use crate::API_REQUESTS_CANCELED_TOTAL_MD;
use crate::API_REQUESTS_COLLECTOR_PATH;
use crate::API_REQUESTS_ERRORS_TOTAL_MD;
use crate::API_REQUESTS_INCOMING_TOTAL_MD;
use crate::API_REQUESTS_IN_FLIGHT_TOTAL_MD;
use crate::API_REQUESTS_TOTAL_MD;
use crate::API_REQUESTS_TTFB_SECONDS_DISTRIBUTION_MD;
use crate::API_REQUESTS_WAITING_TOTAL_MD;
use crate::API_TRAFFIC_RECV_BYTES_MD;
use crate::API_TRAFFIC_SENT_BYTES_MD;
use crate::AUDIT_COLLECTOR_PATH;
use crate::AUDIT_FAILED_MESSAGES_MD;
use crate::AUDIT_TARGET_QUEUE_LENGTH_MD;
use crate::AUDIT_TOTAL_MESSAGES_MD;
use s3lite_service_core::cmd::AppState;
use std::sync::Arc;
use crate::BUCKET_API_COLLECTOR_PATH;
use crate::BUCKET_API_REQUESTS4XX_ERRORS_MD;
use crate::BUCKET_API_REQUESTS5XX_ERRORS_MD;
use crate::BUCKET_API_REQUESTS_CANCELED_MD;
use crate::BUCKET_API_REQUESTS_IN_FLIGHT_MD;
use crate::BUCKET_API_REQUESTS_TOTAL_MD;
use crate::BUCKET_API_REQUESTS_TTFB_SECONDS_DISTRIBUTION_MD;
use crate::BUCKET_API_TRAFFIC_RECV_BYTES_MD;
use crate::BUCKET_API_TRAFFIC_SENT_BYTES_MD;
use crate::BUCKET_REPLICATION_COLLECTOR_PATH;
use crate::BUCKET_REPL_LAST_HR_FAILED_BYTES_MD;
use crate::BUCKET_REPL_LAST_HR_FAILED_COUNT_MD;
use crate::BUCKET_REPL_LAST_MIN_FAILED_BYTES_MD;
use crate::BUCKET_REPL_LAST_MIN_FAILED_COUNT_MD;
use crate::BUCKET_REPL_LATENCY_MS_MD;
use crate::BUCKET_REPL_PROXIED_DELETE_TAGGING_REQUESTS_FAILURES_MD;
use crate::BUCKET_REPL_PROXIED_DELETE_TAGGING_REQUESTS_TOTAL_MD;
use crate::BUCKET_REPL_PROXIED_GET_REQUESTS_FAILURES_MD;
use crate::BUCKET_REPL_PROXIED_GET_REQUESTS_TOTAL_MD;
use crate::BUCKET_REPL_PROXIED_GET_TAGGING_REQUESTS_FAILURES_MD;
use crate::BUCKET_REPL_PROXIED_GET_TAGGING_REQUESTS_TOTAL_MD;
use crate::BUCKET_REPL_PROXIED_HEAD_REQUESTS_FAILURES_MD;
use crate::BUCKET_REPL_PROXIED_HEAD_REQUESTS_TOTAL_MD;
use crate::BUCKET_REPL_PROXIED_PUT_TAGGING_REQUESTS_FAILURES_MD;
use crate::BUCKET_REPL_PROXIED_PUT_TAGGING_REQUESTS_TOTAL_MD;
use crate::BUCKET_REPL_SENT_BYTES_MD;
use crate::BUCKET_REPL_SENT_COUNT_MD;
use crate::BUCKET_REPL_TOTAL_FAILED_BYTES_MD;
use crate::BUCKET_REPL_TOTAL_FAILED_COUNT_MD;
use s3lite_service_core::cmd::BucketMetricsLoaderFn;
use crate::CLUSTER_BASE_PATH;
use crate::CLUSTER_CONFIG_COLLECTOR_PATH;
use crate::CLUSTER_ERASURE_SET_COLLECTOR_PATH;
use crate::CLUSTER_HEALTH_COLLECTOR_PATH;
use crate::CLUSTER_IAM_COLLECTOR_PATH;
use crate::CLUSTER_USAGE_BUCKETS_COLLECTOR_PATH;
use crate::CLUSTER_USAGE_OBJECTS_COLLECTOR_PATH;
use crate::CONFIG_RRS_PARITY_MD;
use crate::CONFIG_STANDARD_PARITY_MD;
use s3lite_service_core::cmd::CollectorPath;
use crate::DRIVE_API_LATENCY_MD;
use crate::DRIVE_AVAILABILITY_ERRORS_MD;
use crate::DRIVE_COUNT_MD;
use crate::DRIVE_FREE_BYTES_MD;
use crate::DRIVE_FREE_INODES_MD;
use crate::DRIVE_HEALTH_MD;
use crate::DRIVE_IO_ERRORS_MD;
use crate::DRIVE_OFFLINE_COUNT_MD;
use crate::DRIVE_ONLINE_COUNT_MD;
use crate::DRIVE_PERC_UTIL_MD;
use crate::DRIVE_READS_AWAIT_MD;
use crate::DRIVE_READS_KB_PER_SEC_MD;
use crate::DRIVE_READS_PER_SEC_MD;
use crate::DRIVE_TIMEOUT_ERRORS_MD;
use crate::DRIVE_TOTAL_BYTES_MD;
use crate::DRIVE_TOTAL_INODES_MD;
use crate::DRIVE_USED_BYTES_MD;
use crate::DRIVE_USED_INODES_MD;
use crate::DRIVE_WAITING_IOMD;
use crate::DRIVE_WRITES_AWAIT_MD;
use crate::DRIVE_WRITES_KB_PER_SEC_MD;
use crate::DRIVE_WRITES_PER_SEC_MD;
use crate::ERASURE_SET_HEALING_DRIVES_COUNT_MD;
use crate::ERASURE_SET_HEALTH_MD;
use crate::ERASURE_SET_ONLINE_DRIVES_COUNT_MD;
use crate::ERASURE_SET_OVERALL_HEALTH_MD;
use crate::ERASURE_SET_OVERALL_WRITE_QUORUM_MD;
use crate::ERASURE_SET_READ_HEALTH_MD;
use crate::ERASURE_SET_READ_QUORUM_MD;
use crate::ERASURE_SET_READ_TOLERANCE_MD;
use crate::ERASURE_SET_WRITE_HEALTH_MD;
use crate::ERASURE_SET_WRITE_QUORUM_MD;
use crate::ERASURE_SET_WRITE_TOLERANCE_MD;
use crate::HEALTH_CAPACITY_RAW_FREE_BYTES_MD;
use crate::HEALTH_CAPACITY_RAW_TOTAL_BYTES_MD;
use crate::HEALTH_CAPACITY_USABLE_FREE_BYTES_MD;
use crate::HEALTH_CAPACITY_USABLE_TOTAL_BYTES_MD;
use crate::HEALTH_DRIVES_COUNT_MD;
use crate::HEALTH_DRIVES_OFFLINE_COUNT_MD;
use crate::HEALTH_DRIVES_ONLINE_COUNT_MD;
use crate::HEALTH_NODES_OFFLINE_COUNT_MD;
use crate::HEALTH_NODES_ONLINE_COUNT_MD;
use std::collections::HashMap;
use crate::ILM_COLLECTOR_PATH;
use crate::ILM_EXPIRY_INCOMPLETE_TOTAL_MD;
use crate::ILM_EXPIRY_PENDING_TASKS_MD;
use crate::ILM_TRANSITION_ACTIVE_TASKS_MD;
use crate::ILM_TRANSITION_MISSED_IMMEDIATE_TASKS_MD;
use crate::ILM_TRANSITION_PENDING_TASKS_MD;
use crate::ILM_VERSIONS_SCANNED_MD;
use crate::INTERNODE_DIALED_ERRORS_TOTAL_MD;
use crate::INTERNODE_DIAL_AVG_TIME_NANOS_MD;
use crate::INTERNODE_ERRORS_TOTAL_MD;
use crate::INTERNODE_RECV_BYTES_TOTAL_MD;
use crate::INTERNODE_SENT_BYTES_TOTAL_MD;
use crate::LAST_SYNC_DURATION_MILLIS_MD;
use crate::LOGGER_WEBHOOK_COLLECTOR_PATH;
use crate::MEM_AVAILABLE_MD;
use crate::MEM_BUFFERS_MD;
use crate::MEM_CACHE_MD;
use crate::MEM_FREE_MD;
use crate::MEM_SHARED_MD;
use crate::MEM_TOTAL_MD;
use crate::MEM_USED_MD;
use crate::MEM_USED_PERC_MD;
use s3lite_service_core::cmd::MetricValues;
use s3lite_service_core::cmd::MetricsCache;
use s3lite_service_core::cmd::MetricsGroup;
use s3lite_service_core::cmd::MetricsLoaderFn;
use crate::MetricsV3Collection;
use crate::NOTIFICATION_COLLECTOR_PATH;
use crate::NOTIFICATION_CURRENT_SEND_IN_PROGRESS_MD;
use crate::NOTIFICATION_EVENTS_ERRORS_TOTAL_MD;
use crate::NOTIFICATION_EVENTS_SENT_TOTAL_MD;
use crate::NOTIFICATION_EVENTS_SKIPPED_TOTAL_MD;
use crate::PLUGIN_AUTHN_SERVICE_FAILED_REQUESTS_MINUTE_MD;
use crate::PLUGIN_AUTHN_SERVICE_LAST_FAIL_SECONDS_MD;
use crate::PLUGIN_AUTHN_SERVICE_LAST_SUCC_SECONDS_MD;
use crate::PLUGIN_AUTHN_SERVICE_SUCC_AVG_RTT_MS_MINUTE_MD;
use crate::PLUGIN_AUTHN_SERVICE_SUCC_MAX_RTT_MS_MINUTE_MD;
use crate::PLUGIN_AUTHN_SERVICE_TOTAL_REQUESTS_MINUTE_MD;
use crate::PROCESS_CPU_TOTAL_SECONDS_MD;
use crate::PROCESS_FILE_DESCRIPTOR_LIMIT_TOTAL_MD;
use crate::PROCESS_FILE_DESCRIPTOR_OPEN_TOTAL_MD;
use crate::PROCESS_GO_ROUTINE_TOTAL_MD;
use crate::PROCESS_IOR_CHAR_BYTES_MD;
use crate::PROCESS_IOW_CHAR_BYTES_MD;
use crate::PROCESS_IO_READ_BYTES_MD;
use crate::PROCESS_IO_WRITE_BYTES_MD;
use crate::PROCESS_LOCKS_READ_TOTAL_MD;
use crate::PROCESS_LOCKS_WRITE_TOTAL_MD;
use crate::PROCESS_RESIDENT_MEMORY_BYTES_MD;
use crate::PROCESS_STARTTIME_SECONDS_MD;
use crate::PROCESS_SYSCALL_READ_TOTAL_MD;
use crate::PROCESS_SYSCALL_WRITE_TOTAL_MD;
use crate::PROCESS_UPTIME_SECONDS_MD;
use crate::PROCESS_VIRTUAL_MEMORY_BYTES_MD;
use crate::PROCESS_VIRTUAL_MEMORY_MAX_BYTES_MD;
use crate::REPLICATION_AVERAGE_ACTIVE_WORKERS_MD;
use crate::REPLICATION_AVERAGE_DATA_TRANSFER_RATE_MD;
use crate::REPLICATION_AVERAGE_QUEUED_BYTES_MD;
use crate::REPLICATION_AVERAGE_QUEUED_COUNT_MD;
use crate::REPLICATION_COLLECTOR_PATH;
use crate::REPLICATION_CURRENT_ACTIVE_WORKERS_MD;
use crate::REPLICATION_CURRENT_DATA_TRANSFER_RATE_MD;
use crate::REPLICATION_LAST_MINUTE_QUEUED_BYTES_MD;
use crate::REPLICATION_LAST_MINUTE_QUEUED_COUNT_MD;
use crate::REPLICATION_MAX_ACTIVE_WORKERS_MD;
use crate::REPLICATION_MAX_DATA_TRANSFER_RATE_MD;
use crate::REPLICATION_MAX_QUEUED_BYTES_MD;
use crate::REPLICATION_MAX_QUEUED_COUNT_MD;
use crate::REPLICATION_MRF_DROPPED_BYTES_MD;
use crate::REPLICATION_MRF_DROPPED_OPERATIONS_MD;
use crate::REPLICATION_RECENT_BACKLOG_COUNT_MD;
use crate::REVOCATION_HEAL_DURATION_MILLIS_MD;
use crate::REVOCATION_HEAL_FAILURES_MD;
use crate::REVOCATION_HEAL_LAST_SUCCESS_MD;
use crate::REVOCATION_RECORDS_MD;
use crate::SCANNER_BUCKET_SCANS_FINISHED_MD;
use crate::SCANNER_BUCKET_SCANS_STARTED_MD;
use crate::SCANNER_COLLECTOR_PATH;
use crate::SCANNER_DIRECTORIES_SCANNED_MD;
use crate::SCANNER_LAST_ACTIVITY_SECONDS_MD;
use crate::SCANNER_OBJECTS_SCANNED_MD;
use crate::SCANNER_VERSIONS_SCANNED_MD;
use crate::SERVER_NAME;
use crate::SINCE_LAST_SYNC_MILLIS_MD;
use crate::SYNC_FAILURES_MD;
use crate::SYNC_SUCCESSES_MD;
use crate::SYSTEM_CPU_COLLECTOR_PATH;
use crate::SYSTEM_DRIVE_COLLECTOR_PATH;
use crate::SYSTEM_MEMORY_COLLECTOR_PATH;
use crate::SYSTEM_NETWORK_INTERNODE_COLLECTOR_PATH;
use crate::SYSTEM_PROCESS_COLLECTOR_PATH;
use crate::SYS_CPU_AVG_IDLE_MD;
use crate::SYS_CPU_AVG_IO_WAIT_MD;
use crate::SYS_CPU_LOAD_MD;
use crate::SYS_CPU_LOAD_PERC_MD;
use crate::SYS_CPU_NICE_MD;
use crate::SYS_CPU_STEAL_MD;
use crate::SYS_CPU_SYSTEM_MD;
use crate::SYS_CPU_USER_MD;
use crate::USAGE_BUCKETS_COUNT_MD;
use crate::USAGE_BUCKET_DELETE_MARKERS_COUNT_MD;
use crate::USAGE_BUCKET_OBJECTS_TOTAL_MD;
use crate::USAGE_BUCKET_OBJECT_SIZE_DISTRIBUTION_MD;
use crate::USAGE_BUCKET_OBJECT_VERSION_COUNT_DISTRIBUTION_MD;
use crate::USAGE_BUCKET_QUOTA_TOTAL_BYTES_MD;
use crate::USAGE_BUCKET_TOTAL_BYTES_MD;
use crate::USAGE_BUCKET_VERSIONS_COUNT_MD;
use crate::USAGE_DELETE_MARKERS_COUNT_MD;
use crate::USAGE_OBJECTS_COUNT_MD;
use crate::USAGE_OBJECTS_DISTRIBUTION_MD;
use crate::USAGE_SINCE_LAST_UPDATE_SECONDS_MD;
use crate::USAGE_TOTAL_BYTES_MD;
use crate::USAGE_VERSIONS_COUNT_MD;
use crate::USAGE_VERSIONS_DISTRIBUTION_MD;
use crate::WEBHOOK_FAILED_MESSAGES_MD;
use crate::WEBHOOK_QUEUE_LENGTH_MD;
use crate::WEBHOOK_TOTAL_MESSAGES_MD;
use crate::join_bucket_loaders;
use crate::join_loaders;
use crate::load_api_requests_http_metrics;
use crate::load_api_requests_network_metrics;
use crate::load_audit_metrics;
use crate::load_bucket_apihttp_metrics;
use crate::load_bucket_replication_metrics;
use crate::load_cluster_iam_metrics;
use crate::load_cluster_notification_metrics;
use crate::load_cluster_replication_metrics;
use crate::load_cluster_scanner_metrics;
use crate::load_cluster_usage_bucket_metrics;
use s3lite_service_core::cmd::load_cpu_metrics;
use crate::load_ilm_metrics;
use crate::load_network_internode_metrics;
use crate::load_process_metrics;
use crate::new_bucket_metrics_group;
use crate::new_metrics_cache;
use crate::new_metrics_group;
use s3lite_ctx::Ctx;
use s3lite_promkit as prom;

fn api_requests_group(app: &'static AppState) -> MetricsGroup {
    let tele: &'static TeleState = &app.tele;
    new_metrics_group(
        API_REQUESTS_COLLECTOR_PATH,
        vec![
            API_REJECTED_AUTH_TOTAL_MD.clone(),
            API_REJECTED_HEADER_TOTAL_MD.clone(),
            API_REJECTED_TIMESTAMP_TOTAL_MD.clone(),
            API_REJECTED_INVALID_TOTAL_MD.clone(),
            API_REQUESTS_WAITING_TOTAL_MD.clone(),
            API_REQUESTS_INCOMING_TOTAL_MD.clone(),
            API_REQUESTS_IN_FLIGHT_TOTAL_MD.clone(),
            API_REQUESTS_TOTAL_MD.clone(),
            API_REQUESTS_ERRORS_TOTAL_MD.clone(),
            API_REQUESTS5XX_ERRORS_TOTAL_MD.clone(),
            API_REQUESTS4XX_ERRORS_TOTAL_MD.clone(),
            API_REQUESTS_CANCELED_TOTAL_MD.clone(),
            API_REQUESTS_TTFB_SECONDS_DISTRIBUTION_MD.clone(),
            API_TRAFFIC_SENT_BYTES_MD.clone(),
            API_TRAFFIC_RECV_BYTES_MD.clone(),
        ],
        join_loaders(vec![
            Arc::new(move |ctx: &Ctx, metrics: &mut MetricValues, cache: &MetricsCache| load_api_requests_http_metrics(tele, ctx, metrics, cache)) as MetricsLoaderFn,
            Arc::new(load_api_requests_ttfb_metrics) as MetricsLoaderFn,
            Arc::new(move |ctx: &Ctx, metrics: &mut MetricValues, cache: &MetricsCache| load_api_requests_network_metrics(tele, ctx, metrics, cache)) as MetricsLoaderFn,
        ]),
    )
}

fn bucket_api_group(app: &'static AppState) -> MetricsGroup {
    let tele: &'static TeleState = &app.tele;
    new_bucket_metrics_group(
        BUCKET_API_COLLECTOR_PATH,
        vec![
            BUCKET_API_TRAFFIC_RECV_BYTES_MD.clone(),
            BUCKET_API_TRAFFIC_SENT_BYTES_MD.clone(),
            BUCKET_API_REQUESTS_IN_FLIGHT_MD.clone(),
            BUCKET_API_REQUESTS_TOTAL_MD.clone(),
            BUCKET_API_REQUESTS_CANCELED_MD.clone(),
            BUCKET_API_REQUESTS4XX_ERRORS_MD.clone(),
            BUCKET_API_REQUESTS5XX_ERRORS_MD.clone(),
            BUCKET_API_REQUESTS_TTFB_SECONDS_DISTRIBUTION_MD.clone(),
        ],
        join_bucket_loaders(vec![
            Arc::new(move |ctx: &Ctx, metrics: &mut MetricValues, cache: &MetricsCache, buckets: &[String]| load_bucket_apihttp_metrics(tele, ctx, metrics, cache, buckets)) as BucketMetricsLoaderFn,
            Arc::new(load_bucket_apittfb_metrics) as BucketMetricsLoaderFn,
        ]),
    )
}

fn bucket_replication_group(app: &'static AppState) -> MetricsGroup {
    new_bucket_metrics_group(
        BUCKET_REPLICATION_COLLECTOR_PATH,
        vec![
            BUCKET_REPL_LAST_HR_FAILED_BYTES_MD.clone(),
            BUCKET_REPL_LAST_HR_FAILED_COUNT_MD.clone(),
            BUCKET_REPL_LAST_MIN_FAILED_BYTES_MD.clone(),
            BUCKET_REPL_LAST_MIN_FAILED_COUNT_MD.clone(),
            BUCKET_REPL_LATENCY_MS_MD.clone(),
            BUCKET_REPL_PROXIED_DELETE_TAGGING_REQUESTS_TOTAL_MD.clone(),
            BUCKET_REPL_PROXIED_GET_REQUESTS_FAILURES_MD.clone(),
            BUCKET_REPL_PROXIED_GET_REQUESTS_TOTAL_MD.clone(),
            BUCKET_REPL_PROXIED_GET_TAGGING_REQUESTS_FAILURES_MD.clone(),
            BUCKET_REPL_PROXIED_GET_TAGGING_REQUESTS_TOTAL_MD.clone(),
            BUCKET_REPL_PROXIED_HEAD_REQUESTS_FAILURES_MD.clone(),
            BUCKET_REPL_PROXIED_HEAD_REQUESTS_TOTAL_MD.clone(),
            BUCKET_REPL_PROXIED_PUT_TAGGING_REQUESTS_FAILURES_MD.clone(),
            BUCKET_REPL_PROXIED_PUT_TAGGING_REQUESTS_TOTAL_MD.clone(),
            BUCKET_REPL_SENT_BYTES_MD.clone(),
            BUCKET_REPL_SENT_COUNT_MD.clone(),
            BUCKET_REPL_TOTAL_FAILED_BYTES_MD.clone(),
            BUCKET_REPL_TOTAL_FAILED_COUNT_MD.clone(),
            BUCKET_REPL_PROXIED_DELETE_TAGGING_REQUESTS_FAILURES_MD.clone(),
        ],
        Arc::new(move |ctx: &Ctx, metrics: &mut MetricValues, cache: &MetricsCache, buckets: &[String]| load_bucket_replication_metrics(app, ctx, metrics, cache, buckets)),
    )
}

fn system_network_internode_group(app: &'static AppState) -> MetricsGroup {
    new_metrics_group(
        SYSTEM_NETWORK_INTERNODE_COLLECTOR_PATH,
        vec![
            INTERNODE_ERRORS_TOTAL_MD.clone(),
            INTERNODE_DIALED_ERRORS_TOTAL_MD.clone(),
            INTERNODE_DIAL_AVG_TIME_NANOS_MD.clone(),
            INTERNODE_SENT_BYTES_TOTAL_MD.clone(),
            INTERNODE_RECV_BYTES_TOTAL_MD.clone(),
        ],
        Arc::new(move |ctx: &Ctx, metrics: &mut MetricValues, cache: &MetricsCache| load_network_internode_metrics(app.host_ports(), &app.tele, ctx, metrics, cache)),
    )
}

fn system_memory_group() -> MetricsGroup {
    new_metrics_group(
        SYSTEM_MEMORY_COLLECTOR_PATH,
        vec![
            MEM_TOTAL_MD.clone(),
            MEM_USED_MD.clone(),
            MEM_FREE_MD.clone(),
            MEM_AVAILABLE_MD.clone(),
            MEM_BUFFERS_MD.clone(),
            MEM_CACHE_MD.clone(),
            MEM_SHARED_MD.clone(),
            MEM_USED_PERC_MD.clone(),
        ],
        Arc::new(load_memory_metrics),
    )
}

fn system_cpu_group(app: &'static AppState) -> MetricsGroup {
    let tele: &'static TeleState = &app.tele;
    new_metrics_group(
        SYSTEM_CPU_COLLECTOR_PATH,
        vec![
            SYS_CPU_AVG_IDLE_MD.clone(),
            SYS_CPU_AVG_IO_WAIT_MD.clone(),
            SYS_CPU_LOAD_MD.clone(),
            SYS_CPU_LOAD_PERC_MD.clone(),
            SYS_CPU_NICE_MD.clone(),
            SYS_CPU_STEAL_MD.clone(),
            SYS_CPU_SYSTEM_MD.clone(),
            SYS_CPU_USER_MD.clone(),
        ],
        Arc::new(move |ctx: &Ctx, metrics: &mut MetricValues, cache: &MetricsCache| load_cpu_metrics(tele, ctx, metrics, cache)),
    )
}

fn system_process_group(app: &'static AppState) -> MetricsGroup {
    new_metrics_group(
        SYSTEM_PROCESS_COLLECTOR_PATH,
        vec![
            PROCESS_LOCKS_READ_TOTAL_MD.clone(),
            PROCESS_LOCKS_WRITE_TOTAL_MD.clone(),
            PROCESS_CPU_TOTAL_SECONDS_MD.clone(),
            PROCESS_GO_ROUTINE_TOTAL_MD.clone(),
            PROCESS_IOR_CHAR_BYTES_MD.clone(),
            PROCESS_IO_READ_BYTES_MD.clone(),
            PROCESS_IOW_CHAR_BYTES_MD.clone(),
            PROCESS_IO_WRITE_BYTES_MD.clone(),
            PROCESS_STARTTIME_SECONDS_MD.clone(),
            PROCESS_UPTIME_SECONDS_MD.clone(),
            PROCESS_FILE_DESCRIPTOR_LIMIT_TOTAL_MD.clone(),
            PROCESS_FILE_DESCRIPTOR_OPEN_TOTAL_MD.clone(),
            PROCESS_SYSCALL_READ_TOTAL_MD.clone(),
            PROCESS_SYSCALL_WRITE_TOTAL_MD.clone(),
            PROCESS_RESIDENT_MEMORY_BYTES_MD.clone(),
            PROCESS_VIRTUAL_MEMORY_BYTES_MD.clone(),
            PROCESS_VIRTUAL_MEMORY_MAX_BYTES_MD.clone(),
        ],
        Arc::new(move |ctx: &Ctx, metrics: &mut MetricValues, cache: &MetricsCache| load_process_metrics(&app.infra, &app.life, app.host_ports(), ctx, metrics, cache)),
    )
}

fn system_drive_group() -> MetricsGroup {
    new_metrics_group(
        SYSTEM_DRIVE_COLLECTOR_PATH,
        vec![
            DRIVE_USED_BYTES_MD.clone(),
            DRIVE_FREE_BYTES_MD.clone(),
            DRIVE_TOTAL_BYTES_MD.clone(),
            DRIVE_USED_INODES_MD.clone(),
            DRIVE_FREE_INODES_MD.clone(),
            DRIVE_TOTAL_INODES_MD.clone(),
            DRIVE_TIMEOUT_ERRORS_MD.clone(),
            DRIVE_IO_ERRORS_MD.clone(),
            DRIVE_AVAILABILITY_ERRORS_MD.clone(),
            DRIVE_WAITING_IOMD.clone(),
            DRIVE_API_LATENCY_MD.clone(),
            DRIVE_HEALTH_MD.clone(),
            DRIVE_OFFLINE_COUNT_MD.clone(),
            DRIVE_ONLINE_COUNT_MD.clone(),
            DRIVE_COUNT_MD.clone(),
            // iostat related
            DRIVE_READS_PER_SEC_MD.clone(),
            DRIVE_READS_KB_PER_SEC_MD.clone(),
            DRIVE_READS_AWAIT_MD.clone(),
            DRIVE_WRITES_PER_SEC_MD.clone(),
            DRIVE_WRITES_KB_PER_SEC_MD.clone(),
            DRIVE_WRITES_AWAIT_MD.clone(),
            DRIVE_PERC_UTIL_MD.clone(),
        ],
        Arc::new(load_drive_metrics),
    )
}

fn cluster_health_group() -> MetricsGroup {
    new_metrics_group(
        CLUSTER_HEALTH_COLLECTOR_PATH,
        vec![
            HEALTH_DRIVES_OFFLINE_COUNT_MD.clone(),
            HEALTH_DRIVES_ONLINE_COUNT_MD.clone(),
            HEALTH_DRIVES_COUNT_MD.clone(),
            HEALTH_NODES_OFFLINE_COUNT_MD.clone(),
            HEALTH_NODES_ONLINE_COUNT_MD.clone(),
            HEALTH_CAPACITY_RAW_TOTAL_BYTES_MD.clone(),
            HEALTH_CAPACITY_RAW_FREE_BYTES_MD.clone(),
            HEALTH_CAPACITY_USABLE_TOTAL_BYTES_MD.clone(),
            HEALTH_CAPACITY_USABLE_FREE_BYTES_MD.clone(),
        ],
        join_loaders(vec![
            Arc::new(load_cluster_health_drive_metrics) as MetricsLoaderFn,
            Arc::new(load_cluster_health_node_metrics) as MetricsLoaderFn,
            Arc::new(load_cluster_health_capacity_metrics) as MetricsLoaderFn,
        ]),
    )
}

fn cluster_usage_objects_group() -> MetricsGroup {
    new_metrics_group(
        CLUSTER_USAGE_OBJECTS_COLLECTOR_PATH,
        vec![
            USAGE_SINCE_LAST_UPDATE_SECONDS_MD.clone(),
            USAGE_TOTAL_BYTES_MD.clone(),
            USAGE_OBJECTS_COUNT_MD.clone(),
            USAGE_VERSIONS_COUNT_MD.clone(),
            USAGE_DELETE_MARKERS_COUNT_MD.clone(),
            USAGE_BUCKETS_COUNT_MD.clone(),
            USAGE_OBJECTS_DISTRIBUTION_MD.clone(),
            USAGE_VERSIONS_DISTRIBUTION_MD.clone(),
        ],
        Arc::new(load_cluster_usage_object_metrics),
    )
}

fn cluster_usage_buckets_group(app: &'static AppState) -> MetricsGroup {
    new_metrics_group(
        CLUSTER_USAGE_BUCKETS_COLLECTOR_PATH,
        vec![
            USAGE_SINCE_LAST_UPDATE_SECONDS_MD.clone(),
            USAGE_BUCKET_TOTAL_BYTES_MD.clone(),
            USAGE_BUCKET_OBJECTS_TOTAL_MD.clone(),
            USAGE_BUCKET_VERSIONS_COUNT_MD.clone(),
            USAGE_BUCKET_DELETE_MARKERS_COUNT_MD.clone(),
            USAGE_BUCKET_QUOTA_TOTAL_BYTES_MD.clone(),
            USAGE_BUCKET_OBJECT_SIZE_DISTRIBUTION_MD.clone(),
            USAGE_BUCKET_OBJECT_VERSION_COUNT_DISTRIBUTION_MD.clone(),
        ],
        Arc::new(move |ctx: &Ctx, metrics: &mut MetricValues, cache: &MetricsCache| load_cluster_usage_bucket_metrics(&app.buckets, ctx, metrics, cache)),
    )
}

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
