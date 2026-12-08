use crate::cmd::{
    AUTH_TOTAL, AVG_ACTIVE_WORKERS, AVG_IN_QUEUE_BYTES, AVG_IN_QUEUE_COUNT,
    AVG_LINK_LATENCY, AVG_TRANSFER_RATE, BUCKET_METRIC_NAMESPACE, CANCELED_TOTAL, CLUSTER_METRIC_NAMESPACE, COUNTER_METRIC, CREDENTIAL_ERRORS, CURR_ACTIVE_WORKERS,
    CURR_IN_QUEUE_BYTES, CURR_IN_QUEUE_COUNT, CURR_TRANSFER_RATE, ERRORS_TOTAL, GAUGE_METRIC, HEADER_TOTAL, HISTOGRAM_METRIC, INCOMING_TOTAL, INFLIGHT_TOTAL, INTER_NODE_METRIC_NAMESPACE, LAST_HOUR_FAILED_BYTES,
    LAST_HOUR_FAILED_COUNT, LAST_MIN_FAILED_BYTES, LAST_MIN_FAILED_COUNT,
    LATENCY_MILLI_SEC, LINK_DOWNTIME_TOTAL_DURATION, LINK_OFFLINE_DURATION, MAX_ACTIVE_WORKERS, MAX_IN_QUEUE_BYTES, MAX_IN_QUEUE_COUNT,
    MAX_LINK_LATENCY, MAX_TRANSFER_RATE, MetricDescription, MetricNamespace,
    NODE_METRIC_NAMESPACE, OBJECTS_SUBSYSTEM,
    PROXIED_DELETE_TAGGING_REQUESTS_TOTAL, PROXIED_DELETE_TAGGING_REQUEST_FAILURES,
    PROXIED_GET_REQUESTS_FAILURES, PROXIED_GET_REQUESTS_TOTAL, PROXIED_GET_TAGGING_REQUESTS_TOTAL,
    PROXIED_GET_TAGGING_REQUEST_FAILURES, PROXIED_HEAD_REQUESTS_FAILURES,
    PROXIED_HEAD_REQUESTS_TOTAL, PROXIED_PUT_TAGGING_REQUESTS_TOTAL,
    PROXIED_PUT_TAGGING_REQUEST_FAILURES,
    RECEIVED_BYTES, RECEIVED_COUNT, RECENT_BACKLOG_COUNT, REPLICATION_SUBSYSTEM,
    REQUESTS_REJECTED_SUBSYSTEM, REQUESTS_SUBSYSTEM,
    S3_METRIC_NAMESPACE, SENT_BYTES, SENT_COUNT,
    SIZE_DISTRIBUTION, TOTAL_FAILED_BYTES, TOTAL_FAILED_COUNT, TOTAL_METRIC, TRAFFIC_SUBSYSTEM, VERSION_DISTRIBUTION, WAITING_TOTAL,
};
use std::borrow::Cow;

pub fn get_cluster_rep_link_curr_offline_duration_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), REPLICATION_SUBSYSTEM, LINK_OFFLINE_DURATION, "Duration of replication link being offline in seconds since last offline event".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_rep_link_total_offline_duration_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), REPLICATION_SUBSYSTEM, LINK_DOWNTIME_TOTAL_DURATION, "Total downtime of replication link in seconds since server uptime".to_string(), GAUGE_METRIC)
}

pub fn get_bucket_rep_latency_md() -> MetricDescription {
    MetricDescription::new(BUCKET_METRIC_NAMESPACE.get().into(), REPLICATION_SUBSYSTEM, LATENCY_MILLI_SEC, "Replication latency in milliseconds".to_string(), HISTOGRAM_METRIC)
}

pub fn get_rep_failed_bytes_last_minute_md(namespace: MetricNamespace) -> MetricDescription {
    MetricDescription::new(namespace, REPLICATION_SUBSYSTEM, LAST_MIN_FAILED_BYTES, "Total number of bytes failed at least once to replicate in the last full minute".to_string(), GAUGE_METRIC)
}

pub fn get_rep_failed_operations_last_minute_md(namespace: MetricNamespace) -> MetricDescription {
    MetricDescription::new(namespace, REPLICATION_SUBSYSTEM, LAST_MIN_FAILED_COUNT, "Total number of objects which failed replication in the last full minute".to_string(), GAUGE_METRIC)
}

pub fn get_rep_failed_bytes_last_hour_md(namespace: MetricNamespace) -> MetricDescription {
    MetricDescription::new(namespace, REPLICATION_SUBSYSTEM, LAST_HOUR_FAILED_BYTES, "Total number of bytes failed at least once to replicate in the last hour".to_string(), GAUGE_METRIC)
}

pub fn get_rep_failed_operations_last_hour_md(namespace: MetricNamespace) -> MetricDescription {
    MetricDescription::new(namespace, REPLICATION_SUBSYSTEM, LAST_HOUR_FAILED_COUNT, "Total number of objects which failed replication in the last hour".to_string(), GAUGE_METRIC)
}

pub fn get_rep_failed_bytes_total_md(namespace: MetricNamespace) -> MetricDescription {
    MetricDescription::new(namespace, REPLICATION_SUBSYSTEM, TOTAL_FAILED_BYTES, "Total number of bytes failed at least once to replicate since server uptime".to_string(), COUNTER_METRIC)
}

pub fn get_rep_failed_operations_total_md(namespace: MetricNamespace) -> MetricDescription {
    MetricDescription::new(namespace, REPLICATION_SUBSYSTEM, TOTAL_FAILED_COUNT, "Total number of objects which failed replication since server uptime".to_string(), COUNTER_METRIC)
}

pub fn get_rep_sent_bytes_md(namespace: MetricNamespace) -> MetricDescription {
    MetricDescription::new(namespace, REPLICATION_SUBSYSTEM, SENT_BYTES, "Total number of bytes replicated to the target".to_string(), COUNTER_METRIC)
}

pub fn get_rep_sent_operations_md(namespace: MetricNamespace) -> MetricDescription {
    MetricDescription::new(namespace, REPLICATION_SUBSYSTEM, SENT_COUNT, "Total number of objects replicated to the target".to_string(), GAUGE_METRIC)
}

pub fn get_rep_received_bytes_md(namespace: MetricNamespace) -> MetricDescription {
    let mut help_text = "Total number of bytes replicated to this bucket from another source bucket".to_string();
    if namespace == CLUSTER_METRIC_NAMESPACE.get() {
        help_text = "Total number of bytes replicated to this cluster from site replication peer".to_string();
    }
    MetricDescription::new(namespace, REPLICATION_SUBSYSTEM, RECEIVED_BYTES, help_text, COUNTER_METRIC)
}

pub fn get_rep_received_operations_md(namespace: MetricNamespace) -> MetricDescription {
    let mut help = "Total number of objects received by this cluster".to_string();
    if namespace == BUCKET_METRIC_NAMESPACE.get() {
        help = "Total number of objects received by this bucket from another source bucket".to_string();
    }
    MetricDescription::new(namespace, REPLICATION_SUBSYSTEM, RECEIVED_COUNT, help, GAUGE_METRIC)
}

pub fn get_cluster_repl_mrf_failed_operations_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), REPLICATION_SUBSYSTEM, RECENT_BACKLOG_COUNT, "Total number of objects seen in replication backlog in the last 5 minutes".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_repl_mrf_dropped_operations_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), REPLICATION_SUBSYSTEM, Cow::Borrowed("mrf_dropped_operations_total"), "Total number of replication MRF entries dropped since server start; entries may refer to the same object".to_string(), COUNTER_METRIC)
}

pub fn get_cluster_repl_mrf_dropped_bytes_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), REPLICATION_SUBSYSTEM, Cow::Borrowed("mrf_dropped_bytes_total"), "Total known bytes of replication MRF entries dropped since server start; delete entries count as zero bytes".to_string(), COUNTER_METRIC)
}

pub fn get_cluster_rep_credential_errors_md(namespace: MetricNamespace) -> MetricDescription {
    MetricDescription::new(namespace, REPLICATION_SUBSYSTEM, CREDENTIAL_ERRORS, "Total number of replication credential errors since server uptime".to_string(), COUNTER_METRIC)
}

pub fn get_cluster_repl_curr_queued_operations_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), REPLICATION_SUBSYSTEM, CURR_IN_QUEUE_COUNT, "Total number of objects queued for replication in the last full minute".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_repl_curr_queued_bytes_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), REPLICATION_SUBSYSTEM, CURR_IN_QUEUE_BYTES, "Total number of bytes queued for replication in the last full minute".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_repl_active_workers_count_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), REPLICATION_SUBSYSTEM, CURR_ACTIVE_WORKERS, "Total number of active replication workers".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_repl_avg_active_workers_count_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), REPLICATION_SUBSYSTEM, AVG_ACTIVE_WORKERS, "Average number of active replication workers".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_repl_max_active_workers_count_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), REPLICATION_SUBSYSTEM, MAX_ACTIVE_WORKERS, "Maximum number of active replication workers seen since server uptime".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_repl_current_transfer_rate_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), REPLICATION_SUBSYSTEM, CURR_TRANSFER_RATE, "Current replication transfer rate in bytes/sec".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_rep_link_latency_max_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), REPLICATION_SUBSYSTEM, MAX_LINK_LATENCY, "Maximum replication link latency in milliseconds seen since server uptime".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_rep_link_latency_avg_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), REPLICATION_SUBSYSTEM, AVG_LINK_LATENCY, "Average replication link latency in milliseconds".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_repl_avg_queued_operations_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), REPLICATION_SUBSYSTEM, AVG_IN_QUEUE_COUNT, "Average number of objects queued for replication since server uptime".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_repl_avg_queued_bytes_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), REPLICATION_SUBSYSTEM, AVG_IN_QUEUE_BYTES, "Average number of bytes queued for replication since server uptime".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_repl_max_queued_operations_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), REPLICATION_SUBSYSTEM, MAX_IN_QUEUE_COUNT, "Maximum number of objects queued for replication since server uptime".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_repl_max_queued_bytes_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), REPLICATION_SUBSYSTEM, MAX_IN_QUEUE_BYTES, "Maximum number of bytes queued for replication since server uptime".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_repl_avg_transfer_rate_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), REPLICATION_SUBSYSTEM, AVG_TRANSFER_RATE, "Average replication transfer rate in bytes/sec".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_repl_max_transfer_rate_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), REPLICATION_SUBSYSTEM, MAX_TRANSFER_RATE, "Maximum replication transfer rate in bytes/sec seen since server uptime".to_string(), GAUGE_METRIC)
}

pub fn get_cluster_repl_proxied_get_operations_md(ns: MetricNamespace) -> MetricDescription {
    MetricDescription::new(ns, REPLICATION_SUBSYSTEM, PROXIED_GET_REQUESTS_TOTAL, "Number of GET requests proxied to replication target".to_string(), COUNTER_METRIC)
}

pub fn get_cluster_repl_proxied_head_operations_md(ns: MetricNamespace) -> MetricDescription {
    MetricDescription::new(ns, REPLICATION_SUBSYSTEM, PROXIED_HEAD_REQUESTS_TOTAL, "Number of HEAD requests proxied to replication target".to_string(), COUNTER_METRIC)
}

pub fn get_cluster_repl_proxied_put_tagging_operations_md(ns: MetricNamespace) -> MetricDescription {
    MetricDescription::new(ns, REPLICATION_SUBSYSTEM, PROXIED_PUT_TAGGING_REQUESTS_TOTAL, "Number of PUT tagging requests proxied to replication target".to_string(), COUNTER_METRIC)
}

pub fn get_cluster_repl_proxied_get_tagging_operations_md(ns: MetricNamespace) -> MetricDescription {
    MetricDescription::new(ns, REPLICATION_SUBSYSTEM, PROXIED_GET_TAGGING_REQUESTS_TOTAL, "Number of GET tagging requests proxied to replication target".to_string(), COUNTER_METRIC)
}

pub fn get_cluster_repl_proxied_rmv_tagging_operations_md(ns: MetricNamespace) -> MetricDescription {
    MetricDescription::new(ns, REPLICATION_SUBSYSTEM, PROXIED_DELETE_TAGGING_REQUESTS_TOTAL, "Number of DELETE tagging requests proxied to replication target".to_string(), COUNTER_METRIC)
}

pub fn get_cluster_repl_proxied_get_failed_operations_md(ns: MetricNamespace) -> MetricDescription {
    MetricDescription::new(ns, REPLICATION_SUBSYSTEM, PROXIED_GET_REQUESTS_FAILURES, "Number of failures in GET requests proxied to replication target".to_string(), COUNTER_METRIC)
}

pub fn get_cluster_repl_proxied_head_failed_operations_md(ns: MetricNamespace) -> MetricDescription {
    MetricDescription::new(ns, REPLICATION_SUBSYSTEM, PROXIED_HEAD_REQUESTS_FAILURES, "Number of failures in HEAD requests proxied to replication target".to_string(), COUNTER_METRIC)
}

pub fn get_cluster_repl_proxied_put_tagging_failed_operations_md(ns: MetricNamespace) -> MetricDescription {
    MetricDescription::new(ns, REPLICATION_SUBSYSTEM, PROXIED_PUT_TAGGING_REQUEST_FAILURES, "Number of failures in PUT tagging proxy requests to replication target".to_string(), COUNTER_METRIC)
}

pub fn get_cluster_repl_proxied_get_tagging_failed_operations_md(ns: MetricNamespace) -> MetricDescription {
    MetricDescription::new(ns, REPLICATION_SUBSYSTEM, PROXIED_GET_TAGGING_REQUEST_FAILURES, "Number of failures in GET tagging proxy requests to replication target".to_string(), COUNTER_METRIC)
}

pub fn get_cluster_repl_proxied_rmv_tagging_failed_operations_md(ns: MetricNamespace) -> MetricDescription {
    MetricDescription::new(ns, REPLICATION_SUBSYSTEM, PROXIED_DELETE_TAGGING_REQUEST_FAILURES, "Number of  failures in DELETE tagging proxy requests to replication target".to_string(), COUNTER_METRIC)
}

pub fn get_bucket_object_distribution_md() -> MetricDescription {
    MetricDescription::new(BUCKET_METRIC_NAMESPACE.get().into(), OBJECTS_SUBSYSTEM, SIZE_DISTRIBUTION, "Distribution of object sizes in the bucket, includes label for the bucket name".to_string(), HISTOGRAM_METRIC)
}

pub fn get_bucket_object_versions_md() -> MetricDescription {
    MetricDescription::new(BUCKET_METRIC_NAMESPACE.get().into(), OBJECTS_SUBSYSTEM, VERSION_DISTRIBUTION, "Distribution of object sizes in the bucket, includes label for the bucket name".to_string(), HISTOGRAM_METRIC)
}

pub fn get_internode_failed_requests() -> MetricDescription {
    MetricDescription::new(INTER_NODE_METRIC_NAMESPACE.get().into(), TRAFFIC_SUBSYSTEM, ERRORS_TOTAL, "Total number of failed internode calls".to_string(), COUNTER_METRIC)
}

pub fn get_internode_tcp_dial_timeout() -> MetricDescription {
    MetricDescription::new(INTER_NODE_METRIC_NAMESPACE.get().into(), TRAFFIC_SUBSYSTEM, Cow::Borrowed("dial_errors"), "Total number of internode TCP dial timeouts and errors".to_string(), COUNTER_METRIC)
}

pub fn get_internode_tcp_avg_duration() -> MetricDescription {
    MetricDescription::new(INTER_NODE_METRIC_NAMESPACE.get().into(), TRAFFIC_SUBSYSTEM, Cow::Borrowed("dial_avg_time"), "Average time of internodes TCP dial calls".to_string(), GAUGE_METRIC)
}

pub fn get_inter_node_sent_bytes_md() -> MetricDescription {
    MetricDescription::new(INTER_NODE_METRIC_NAMESPACE.get().into(), TRAFFIC_SUBSYSTEM, SENT_BYTES, "Total number of bytes sent to the other peer nodes".to_string(), COUNTER_METRIC)
}

pub fn get_inter_node_received_bytes_md() -> MetricDescription {
    MetricDescription::new(INTER_NODE_METRIC_NAMESPACE.get().into(), TRAFFIC_SUBSYSTEM, RECEIVED_BYTES, "Total number of bytes received from other peer nodes".to_string(), COUNTER_METRIC)
}

pub fn get_s3_sent_bytes_md() -> MetricDescription {
    MetricDescription::new(S3_METRIC_NAMESPACE.get().into(), TRAFFIC_SUBSYSTEM, SENT_BYTES, "Total number of s3 bytes sent".to_string(), COUNTER_METRIC)
}

pub fn get_s3_received_bytes_md() -> MetricDescription {
    MetricDescription::new(S3_METRIC_NAMESPACE.get().into(), TRAFFIC_SUBSYSTEM, RECEIVED_BYTES, "Total number of s3 bytes received".to_string(), COUNTER_METRIC)
}

pub fn get_s3_requests_in_flight_md() -> MetricDescription {
    MetricDescription::new(S3_METRIC_NAMESPACE.get().into(), REQUESTS_SUBSYSTEM, INFLIGHT_TOTAL, "Total number of S3 requests currently in flight".to_string(), GAUGE_METRIC)
}

pub fn get_s3_requests_in_queue_md() -> MetricDescription {
    MetricDescription::new(S3_METRIC_NAMESPACE.get().into(), REQUESTS_SUBSYSTEM, WAITING_TOTAL, "Total number of S3 requests in the waiting queue".to_string(), GAUGE_METRIC)
}

pub fn get_incoming_s3_requests_md() -> MetricDescription {
    MetricDescription::new(S3_METRIC_NAMESPACE.get().into(), REQUESTS_SUBSYSTEM, INCOMING_TOTAL, "Total number of incoming S3 requests".to_string(), GAUGE_METRIC)
}

pub fn get_s3_requests_total_md() -> MetricDescription {
    MetricDescription::new(S3_METRIC_NAMESPACE.get().into(), REQUESTS_SUBSYSTEM, TOTAL_METRIC, "Total number of S3 requests".to_string(), COUNTER_METRIC)
}

pub fn get_s3_requests_errors_md() -> MetricDescription {
    MetricDescription::new(S3_METRIC_NAMESPACE.get().into(), REQUESTS_SUBSYSTEM, ERRORS_TOTAL, "Total number of S3 requests with (4xx and 5xx) errors".to_string(), COUNTER_METRIC)
}

pub fn get_s3_requests4xx_errors_md() -> MetricDescription {
    MetricDescription::new(S3_METRIC_NAMESPACE.get().into(), REQUESTS_SUBSYSTEM, Cow::Owned(format!("4xx_{ERRORS_TOTAL}")), "Total number of S3 requests with (4xx) errors".to_string(), COUNTER_METRIC)
}

pub fn get_s3_requests5xx_errors_md() -> MetricDescription {
    MetricDescription::new(S3_METRIC_NAMESPACE.get().into(), REQUESTS_SUBSYSTEM, Cow::Owned(format!("5xx_{ERRORS_TOTAL}")), "Total number of S3 requests with (5xx) errors".to_string(), COUNTER_METRIC)
}

pub fn get_s3_requests_canceled_md() -> MetricDescription {
    MetricDescription::new(S3_METRIC_NAMESPACE.get().into(), REQUESTS_SUBSYSTEM, CANCELED_TOTAL, "Total number of S3 requests that were canceled by the client".to_string(), COUNTER_METRIC)
}

pub fn get_s3_rejected_auth_requests_total_md() -> MetricDescription {
    MetricDescription::new(S3_METRIC_NAMESPACE.get().into(), REQUESTS_REJECTED_SUBSYSTEM, AUTH_TOTAL, "Total number of S3 requests rejected for auth failure".to_string(), COUNTER_METRIC)
}

pub fn get_s3_rejected_header_requests_total_md() -> MetricDescription {
    MetricDescription::new(S3_METRIC_NAMESPACE.get().into(), REQUESTS_REJECTED_SUBSYSTEM, HEADER_TOTAL, "Total number of S3 requests rejected for invalid header".to_string(), COUNTER_METRIC)
}
