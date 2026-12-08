//! PORT OF go-src/cmd/metrics-v2.go (4471 lines)

#![warn(unused_must_use)]

#[cfg(test)]
mod impl_metrics_group_v2_tests;
#[cfg(test)]
mod get_bucket_traffic_received_bytes_tests;
#[cfg(test)]
mod get_srv_proc_metrics_tests;
#[cfg(test)]
mod get_bucket_s3_requests_canceled_md_tests;
#[cfg(test)]
mod get_replication_node_metrics_tests;
#[cfg(test)]
mod get_node_health_metrics_tests;
#[cfg(test)]
mod get_http_metrics_tests;
#[cfg(test)]
mod get_bucket_usage_metrics_tests;
#[cfg(test)]
mod get_local_storage_metrics_tests;
#[cfg(test)]
mod get_cluster_storage_metrics_tests;
#[cfg(test)]
mod report_metrics_tests;
#[cfg(test)]
mod init_metrics_tests;

mod total_md;
mod cluster_md;
mod md_srv;
mod metrics_node;
mod metrics_http;
mod cluster_metrics;
mod metrics_cluster;
mod metrics_handler;
mod constants_bucket;
mod constants_kms;
mod cluster_usage;
mod srv_bucket_collector_impls;
mod srv_cluster_collector_impls;
mod srv_node_collector_impls;
mod sample_slot;
mod scrape_source;

pub use total_md::{
    get_bucket_traffic_received_bytes, get_bucket_traffic_sent_bytes,
    get_bucket_usage_delete_markers_total_md, get_bucket_usage_last_scan_activity_md,
    get_bucket_usage_objects_total_md, get_bucket_usage_quota_total_bytes_md,
    get_bucket_usage_total_bytes_md, get_bucket_usage_versions_total_md,
    get_cluster_buckets_total_md, get_cluster_capacity_free_bytes_md,
    get_cluster_capacity_total_bytes_md, get_cluster_capacity_usage_bytes_md,
    get_cluster_capacity_usage_free_bytes_md, get_cluster_drives_offline_total_md,
    get_cluster_drives_online_total_md, get_cluster_drives_total_md,
    get_cluster_object_distribution_md, get_cluster_object_versions_md,
    get_cluster_rep_link_latency_curr_md, get_cluster_rep_link_online_md,
    get_cluster_usage_delete_markers_total_md, get_cluster_usage_objects_total_md,
    get_cluster_usage_total_bytes_md, get_cluster_usage_versions_total_md,
    get_node_drive_api_latency_md, get_node_drive_availability_errors_md,
    get_node_drive_free_bytes_md, get_node_drive_io_errors_md, get_node_drive_timeout_errors_md,
    get_node_drive_total_bytes_md, get_node_drive_used_bytes_md, get_node_drive_waiting_iomd,
    get_node_drives_free_inodes_md, get_node_drives_offline_total_md,
    get_node_drives_online_total_md, get_node_drives_total_md, get_node_rrs_parity_md,
    get_node_standard_parity_md, get_usage_last_scan_activity_md, init_metrics_v2,
    time_since_nanos,
};
pub use cluster_md::{
    get_bucket_object_distribution_md, get_bucket_object_versions_md, get_bucket_rep_latency_md,
    get_cluster_rep_credential_errors_md, get_cluster_rep_link_curr_offline_duration_md,
    get_cluster_rep_link_latency_avg_md, get_cluster_rep_link_latency_max_md,
    get_cluster_rep_link_total_offline_duration_md, get_cluster_repl_active_workers_count_md,
    get_cluster_repl_avg_active_workers_count_md, get_cluster_repl_avg_queued_bytes_md,
    get_cluster_repl_avg_queued_operations_md, get_cluster_repl_avg_transfer_rate_md,
    get_cluster_repl_curr_queued_bytes_md, get_cluster_repl_curr_queued_operations_md,
    get_cluster_repl_current_transfer_rate_md, get_cluster_repl_max_active_workers_count_md,
    get_cluster_repl_max_queued_bytes_md, get_cluster_repl_max_queued_operations_md,
    get_cluster_repl_max_transfer_rate_md, get_cluster_repl_mrf_dropped_bytes_md,
    get_cluster_repl_mrf_dropped_operations_md, get_cluster_repl_mrf_failed_operations_md,
    get_cluster_repl_proxied_get_failed_operations_md, get_cluster_repl_proxied_get_operations_md,
    get_cluster_repl_proxied_get_tagging_failed_operations_md,
    get_cluster_repl_proxied_get_tagging_operations_md,
    get_cluster_repl_proxied_head_failed_operations_md,
    get_cluster_repl_proxied_head_operations_md,
    get_cluster_repl_proxied_put_tagging_failed_operations_md,
    get_cluster_repl_proxied_put_tagging_operations_md,
    get_cluster_repl_proxied_rmv_tagging_failed_operations_md,
    get_cluster_repl_proxied_rmv_tagging_operations_md, get_incoming_s3_requests_md,
    get_inter_node_received_bytes_md, get_inter_node_sent_bytes_md, get_internode_failed_requests,
    get_internode_tcp_avg_duration, get_internode_tcp_dial_timeout,
    get_rep_failed_bytes_last_hour_md, get_rep_failed_bytes_last_minute_md,
    get_rep_failed_bytes_total_md, get_rep_failed_operations_last_hour_md,
    get_rep_failed_operations_last_minute_md, get_rep_failed_operations_total_md,
    get_rep_received_bytes_md, get_rep_received_operations_md, get_rep_sent_bytes_md,
    get_rep_sent_operations_md, get_s3_received_bytes_md, get_s3_rejected_auth_requests_total_md,
    get_s3_rejected_header_requests_total_md, get_s3_requests4xx_errors_md,
    get_s3_requests5xx_errors_md, get_s3_requests_canceled_md, get_s3_requests_errors_md,
    get_s3_requests_in_flight_md, get_s3_requests_in_queue_md, get_s3_requests_total_md,
    get_s3_sent_bytes_md,
};
pub use md_srv::{
    get_bucket_s3_requests4xx_errors_md, get_bucket_s3_requests5xx_errors_md,
    get_bucket_s3_requests_canceled_md, get_bucket_s3_requests_in_flight_md,
    get_bucket_s3_requests_total_md, get_bucket_ttfb_distribution_md, get_bucket_ttfb_metric,
    get_expiry_pending_tasks_md, get_runtime_task_metrics, get_heal_last_activity_time_md,
    get_heal_objects_fail_total_md, get_heal_objects_heal_total_md, get_heal_objects_total_md,
    get_node_offline_total_md, get_node_online_total_md,
    get_s3_rejected_invalid_requests_total_md, get_s3_rejected_timestamp_requests_total_md,
    get_s3_ttfb_distribution_md, get_s3_ttfb_metric, get_srv_commit_md, get_srv_fd_limit_md,
    get_srv_fd_open_md, get_srv_task_count_md, get_srv_proc_metrics,
    get_srv_process_cpu_time, get_srv_process_io_read_bytes_md,
    get_srv_process_io_read_cached_bytes_md, get_srv_process_io_write_bytes_md,
    get_srv_process_io_write_cached_bytes_md, get_srv_process_resident_memory,
    get_srv_process_start_time_md, get_srv_process_sys_call_rmd, get_srv_process_sys_call_wmd,
    get_srv_process_uptime_md, get_srv_process_virtual_memory, get_srv_version_md,
    get_tier_metrics, get_transition_active_tasks_md, get_transition_missed_tasks_md,
    get_transition_pending_tasks_md,
};
pub use metrics_node::{
    get_iam_node_metrics, get_ilm_node_metrics, get_replication_node_metrics,
    get_replication_site_metrics, get_scanner_node_metrics, get_srv_version_metrics,
};
pub use metrics_http::{
    get_dist_lock_metrics, get_failed_items, get_healed_items, get_http_metrics,
    get_network_metrics, get_node_health_metrics, get_notification_metrics, get_objects_scanned,
    get_srv_healing_metrics,
};
pub use cluster_metrics::{
    get_bucket_usage_metrics, get_cluster_tier_metrics, get_cluster_transitioned_bytes_md,
    get_cluster_transitioned_objects_md, get_cluster_transitioned_versions_md,
    get_cluster_usage_metrics,
};
pub use metrics_cluster::{
    collect_metric, get_batch_jobs_metrics, get_cluster_erasure_set_healing_drives_md,
    get_cluster_erasure_set_health_status_md, get_cluster_erasure_set_online_drives_md,
    get_cluster_erasure_set_read_quorum_md, get_cluster_erasure_set_write_quorum_md,
    get_cluster_health_metrics, get_cluster_health_status_md, get_cluster_storage_metrics,
    get_cluster_write_quorum_md, get_kms_metrics, get_kms_node_metrics, get_local_storage_metrics,
    get_webhook_metrics,
};
pub use metrics_handler::{
    drain_samples, get_ordered_label_value_arrays, metrics_bucket_handler, metrics_http_handler,
    metrics_node_handler, metrics_server_handler, new_srv_bucket_collector,
    new_srv_cluster_collector, new_srv_collector_node, populate_and_publish, report_metrics,
    to_snake,
};
pub use constants_bucket::{
    AUDIT_SUBSYSTEM, AUTH_TOTAL, AVG_ACTIVE_WORKERS, AVG_IN_QUEUE_BYTES, AVG_IN_QUEUE_COUNT,
    AVG_LINK_LATENCY, AVG_TRANSFER_RATE, BUCKETS_SUBSYSTEM, BUCKET_METRIC_NAMESPACE,
    CANCELED_TOTAL, CAPACITY_RAW_SUBSYSTEM, CAPACITY_USABLE_SUBSYSTEM, CLUSTER_METRIC_NAMESPACE,
    COMMIT_INFO, CPU_METRIC, CREDENTIAL_ERRORS, CURR_ACTIVE_WORKERS, CURR_IN_QUEUE_BYTES,
    CURR_IN_QUEUE_COUNT, CURR_LINK_LATENCY, CURR_TRANSFER_RATE, DELETE_MARKER_TOTAL, ERRORS_TOTAL,
    EXPIRY_MISSED_FREE_VERSIONS, EXPIRY_MISSED_TASKS, EXPIRY_MISSED_TIER_JOURNAL_TASKS,
    EXPIRY_NUM_WORKERS, FILE_DESCRIPTOR_SUBSYSTEM, FREE_BYTES, FREE_INODES, RUNTIME_TASKS,
    HEADER_TOTAL, HEAL_METRIC_NAMESPACE, HEAL_TOTAL, IAM_SUBSYSTEM, ILM_SUBSYSTEM, INCOMING_TOTAL,
    INFLIGHT_TOTAL, INTER_NODE_METRIC_NAMESPACE, INVALID_TOTAL, IO_SUBSYSTEM, KMS_ONLINE,
    KMS_REQUESTS_ERROR, KMS_REQUESTS_SUCCESS, KMS_SUBSYSTEM, LAST_ACTIVITY_TIME,
    LAST_HOUR_FAILED_BYTES, LAST_HOUR_FAILED_COUNT, LAST_MIN_FAILED_BYTES, LAST_MIN_FAILED_COUNT,
    LATENCY_MICRO_SEC, LATENCY_MILLI_SEC, LIMIT_TOTAL, LINK_DOWNTIME_TOTAL_DURATION,
    LINK_OFFLINE_DURATION, LINK_ONLINE, MAX_ACTIVE_WORKERS, MAX_IN_QUEUE_BYTES,
    MAX_IN_QUEUE_COUNT, MAX_LINK_LATENCY, MAX_TRANSFER_RATE, MEMORY, NODES_SUBSYSTEM,
    NOTIFY_SUBSYSTEM, OBJECTS_SUBSYSTEM, OBJECT_TOTAL, OFFLINE_TOTAL, ONLINE_TOTAL, OPEN_TOTAL,
    PROCESS_SUBSYSTEM, PROXIED_DELETE_TAGGING_REQUESTS_TOTAL,
    PROXIED_DELETE_TAGGING_REQUEST_FAILURES, PROXIED_GET_REQUESTS_FAILURES,
    PROXIED_GET_REQUESTS_TOTAL, PROXIED_GET_TAGGING_REQUESTS_TOTAL,
    PROXIED_GET_TAGGING_REQUEST_FAILURES, PROXIED_HEAD_REQUESTS_FAILURES,
    PROXIED_HEAD_REQUESTS_TOTAL, PROXIED_PUT_TAGGING_REQUESTS_TOTAL,
    PROXIED_PUT_TAGGING_REQUEST_FAILURES, QUOTA_SUBSYSTEM, RCHAR_BYTES, READ_BYTES, READ_TOTAL,
    RECEIVED_BYTES, RECEIVED_COUNT, RECENT_BACKLOG_COUNT, REQUESTS_REJECTED_SUBSYSTEM,
    REQUESTS_SUBSYSTEM, S3_METRIC_NAMESPACE, SCANNER_SUBSYSTEM, SENT_BYTES, SENT_COUNT,
    SIZE_DISTRIBUTION, SOFTWARE_SUBSYSTEM, SRV_METRIC_NAMESPACE, START_TIME_METRIC,
    STORAGE_CLASS_SUBSYSTEM, SYS_CALL_SUBSYSTEM, TIMESTAMP_TOTAL, TIME_SUBSYSTEM, TOTAL_BYTES,
    TOTAL_FAILED_BYTES, TOTAL_FAILED_COUNT, TOTAL_METRIC, TRAFFIC_SUBSYSTEM, TRANSITIONED_BYTES,
    TRANSITIONED_OBJECTS, TRANSITIONED_VERSIONS, TRANSITION_MISSED_TASKS, TTFB_DISTRIBUTION,
    TTFB_SUBSYSTEM, UP_TIME, USAGE_SUBSYSTEM, USED_BYTES, VERSION_DISTRIBUTION, VERSION_INFO,
    VERSION_TOTAL, VIRTUAL_MEMORY, WAITING_TOTAL, WCHAR_BYTES, WEBHOOK_SUBSYSTEM, WRITE_BYTES,
    WRITE_TOTAL,
};
pub use constants_kms::{HISTOGRAM_METRIC, KMS_REQUESTS_FAIL, SERVER_NAME, WEBHOOK_ONLINE};
pub use cluster_usage::ClusterUsage;
pub use sample_slot::SampleSlot;
pub use scrape_source::ScrapeSource;

#[cfg(test)]
use cluster_metrics::local_drive_metrics;
#[cfg(test)]
use metrics_handler::collect_metric_logging;
