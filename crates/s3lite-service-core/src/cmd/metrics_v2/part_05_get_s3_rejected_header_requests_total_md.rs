
use crate::cmd::BUCKET_METRIC_NAMESPACE;
use crate::cmd::CLUSTER_METRIC_NAMESPACE;
use crate::cmd::COMMIT_INFO;
use crate::cmd::COUNTER_METRIC;
use crate::cmd::CPU_METRIC;
use crate::cmd::ERRORS_TOTAL;
use crate::cmd::FILE_DESCRIPTOR_SUBSYSTEM;
use crate::cmd::GAUGE_METRIC;
use crate::cmd::GO_ROUTINES;
use crate::cmd::HEADER_TOTAL;
use crate::cmd::HEAL_METRIC_NAMESPACE;
use crate::cmd::HEAL_TOTAL;
use crate::cmd::INVALID_TOTAL;
use crate::cmd::IO_SUBSYSTEM;
use crate::cmd::LAST_ACTIVITY_TIME;
use crate::cmd::LIMIT_TOTAL;
use crate::cmd::MEMORY;
use crate::cmd::MetricDescription;
use crate::cmd::NODES_SUBSYSTEM;
use crate::cmd::NODE_METRIC_NAMESPACE;
use crate::cmd::OBJECTS_SUBSYSTEM;
use crate::cmd::OFFLINE_TOTAL;
use crate::cmd::ONLINE_TOTAL;
use crate::cmd::OPEN_TOTAL;
use crate::cmd::PROCESS_SUBSYSTEM;
use crate::cmd::RCHAR_BYTES;
use crate::cmd::READ_BYTES;
use crate::cmd::READ_TOTAL;
use crate::cmd::REQUESTS_REJECTED_SUBSYSTEM;
use crate::cmd::S3_METRIC_NAMESPACE;
use crate::cmd::SOFTWARE_SUBSYSTEM;
use crate::cmd::SRV_METRIC_NAMESPACE;
use crate::cmd::START_TIME_METRIC;
use crate::cmd::SYS_CALL_SUBSYSTEM;
use crate::cmd::TIMESTAMP_TOTAL;
use crate::cmd::TIME_SUBSYSTEM;
use crate::cmd::TOTAL_METRIC;
use crate::cmd::TTFB_DISTRIBUTION;
use crate::cmd::TTFB_SUBSYSTEM;
use crate::cmd::UP_TIME;
use crate::cmd::VERSION_INFO;
use crate::cmd::VIRTUAL_MEMORY;
use crate::cmd::WCHAR_BYTES;
use crate::cmd::WRITE_BYTES;
use crate::cmd::WRITE_TOTAL;
pub(crate) fn get_s3_rejected_header_requests_total_md() -> MetricDescription {
    MetricDescription::new(S3_METRIC_NAMESPACE, REQUESTS_REJECTED_SUBSYSTEM, HEADER_TOTAL, "Total number of S3 requests rejected for invalid header".to_string(), COUNTER_METRIC)
}

pub(crate) fn get_s3_rejected_timestamp_requests_total_md() -> MetricDescription {
    MetricDescription::new(S3_METRIC_NAMESPACE, REQUESTS_REJECTED_SUBSYSTEM, TIMESTAMP_TOTAL, "Total number of S3 requests rejected for invalid timestamp".to_string(), COUNTER_METRIC)
}

pub(crate) fn get_s3_rejected_invalid_requests_total_md() -> MetricDescription {
    MetricDescription::new(S3_METRIC_NAMESPACE, REQUESTS_REJECTED_SUBSYSTEM, INVALID_TOTAL, "Total number of invalid S3 requests".to_string(), COUNTER_METRIC)
}

pub(crate) fn get_heal_objects_total_md() -> MetricDescription {
    MetricDescription::new(HEAL_METRIC_NAMESPACE, OBJECTS_SUBSYSTEM, TOTAL_METRIC, "Objects scanned since server uptime".to_string(), COUNTER_METRIC)
}

pub(crate) fn get_heal_objects_heal_total_md() -> MetricDescription {
    MetricDescription::new(HEAL_METRIC_NAMESPACE, OBJECTS_SUBSYSTEM, HEAL_TOTAL, "Objects healed since server uptime".to_string(), COUNTER_METRIC)
}

pub(crate) fn get_heal_objects_fail_total_md() -> MetricDescription {
    MetricDescription::new(HEAL_METRIC_NAMESPACE, OBJECTS_SUBSYSTEM, ERRORS_TOTAL, "Objects with healing failed since server uptime".to_string(), COUNTER_METRIC)
}

pub(crate) fn get_heal_last_activity_time_md() -> MetricDescription {
    MetricDescription::new(HEAL_METRIC_NAMESPACE, TIME_SUBSYSTEM, LAST_ACTIVITY_TIME, "Time elapsed (in nano seconds) since last self healing activity".to_string(), GAUGE_METRIC)
}

pub(crate) fn get_node_online_total_md() -> MetricDescription {
    MetricDescription::new(CLUSTER_METRIC_NAMESPACE, NODES_SUBSYSTEM, ONLINE_TOTAL, "Total number of s3.lite nodes online".to_string(), GAUGE_METRIC)
}

pub(crate) fn get_node_offline_total_md() -> MetricDescription {
    MetricDescription::new(CLUSTER_METRIC_NAMESPACE, NODES_SUBSYSTEM, OFFLINE_TOTAL, "Total number of s3.lite nodes offline".to_string(), GAUGE_METRIC)
}

pub(crate) fn get_srv_version_md() -> MetricDescription {
    MetricDescription::new(SRV_METRIC_NAMESPACE, SOFTWARE_SUBSYSTEM, VERSION_INFO, "s3.lite Release tag for the server".to_string(), GAUGE_METRIC)
}

pub(crate) fn get_srv_commit_md() -> MetricDescription {
    MetricDescription::new(SRV_METRIC_NAMESPACE, SOFTWARE_SUBSYSTEM, COMMIT_INFO, "Git commit hash for the s3.lite release".to_string(), GAUGE_METRIC)
}

pub(crate) fn get_s3_ttfb_distribution_md() -> MetricDescription {
    MetricDescription::new(S3_METRIC_NAMESPACE, TTFB_SUBSYSTEM, TTFB_DISTRIBUTION, "Distribution of time to first byte across API calls".to_string(), GAUGE_METRIC)
}

pub(crate) fn get_bucket_ttfb_distribution_md() -> MetricDescription {
    MetricDescription::new(BUCKET_METRIC_NAMESPACE, TTFB_SUBSYSTEM, TTFB_DISTRIBUTION, "Distribution of time to first byte across API calls per bucket".to_string(), GAUGE_METRIC)
}

pub(crate) fn get_srv_fd_open_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE, FILE_DESCRIPTOR_SUBSYSTEM, OPEN_TOTAL, "Total number of open file descriptors by the s3.lite Server process".to_string(), GAUGE_METRIC)
}

pub(crate) fn get_srv_fd_limit_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE, FILE_DESCRIPTOR_SUBSYSTEM, LIMIT_TOTAL, "Limit on total number of open file descriptors for the s3.lite Server process".to_string(), GAUGE_METRIC)
}

pub(crate) fn get_srv_process_io_write_bytes_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE, IO_SUBSYSTEM, WRITE_BYTES, "Total bytes written by the process to the underlying storage system, /proc/[pid]/io write_bytes".to_string(), COUNTER_METRIC)
}

pub(crate) fn get_srv_process_io_read_bytes_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE, IO_SUBSYSTEM, READ_BYTES, "Total bytes read by the process from the underlying storage system, /proc/[pid]/io read_bytes".to_string(), COUNTER_METRIC)
}

pub(crate) fn get_srv_process_io_write_cached_bytes_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE, IO_SUBSYSTEM, WCHAR_BYTES, "Total bytes written by the process to the underlying storage system including page cache, /proc/[pid]/io wchar".to_string(), COUNTER_METRIC)
}

pub(crate) fn get_srv_process_io_read_cached_bytes_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE, IO_SUBSYSTEM, RCHAR_BYTES, "Total bytes read by the process from the underlying storage system including cache, /proc/[pid]/io rchar".to_string(), COUNTER_METRIC)
}

pub(crate) fn get_srv_process_sys_call_rmd() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE, SYS_CALL_SUBSYSTEM, READ_TOTAL, "Total read SysCalls to the kernel. /proc/[pid]/io syscr".to_string(), COUNTER_METRIC)
}

pub(crate) fn get_srv_process_sys_call_wmd() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE, SYS_CALL_SUBSYSTEM, WRITE_TOTAL, "Total write SysCalls to the kernel. /proc/[pid]/io syscw".to_string(), COUNTER_METRIC)
}

pub(crate) fn get_srv_go_routine_count_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE, GO_ROUTINES, TOTAL_METRIC, "Total number of go routines running".to_string(), GAUGE_METRIC)
}

pub(crate) fn get_srv_process_start_time_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE, PROCESS_SUBSYSTEM, START_TIME_METRIC, "Start time for s3.lite process per node, time in seconds since Unix epoc".to_string(), GAUGE_METRIC)
}

pub(crate) fn get_srv_process_uptime_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE, PROCESS_SUBSYSTEM, UP_TIME, "Uptime for s3.lite process per node in seconds".to_string(), GAUGE_METRIC)
}

pub(crate) fn get_srv_process_resident_memory() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE, PROCESS_SUBSYSTEM, MEMORY, "Resident memory size in bytes".to_string(), GAUGE_METRIC)
}

pub(crate) fn get_srv_process_virtual_memory() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE, PROCESS_SUBSYSTEM, VIRTUAL_MEMORY, "Virtual memory size in bytes".to_string(), GAUGE_METRIC)
}

pub(crate) fn get_srv_process_cpu_time() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE, PROCESS_SUBSYSTEM, CPU_METRIC, "Total user and system CPU time spent in seconds".to_string(), COUNTER_METRIC)
}
