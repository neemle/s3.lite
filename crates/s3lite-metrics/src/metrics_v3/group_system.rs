use crate::cmd::TeleState;
use s3lite_service_core::cmd::load_memory_metrics;
use crate::{
    load_cluster_health_capacity_metrics, load_cluster_health_drive_metrics,
    load_cluster_health_node_metrics, load_cluster_usage_object_metrics, load_drive_metrics,
};
use std::sync::Arc;
use s3lite_service_core::cmd::{
    AppState, MetricValues, MetricsCache, MetricsGroup,
    MetricsLoaderFn, load_cpu_metrics,
};
use crate::{
    CLUSTER_HEALTH_COLLECTOR_PATH,
    CLUSTER_USAGE_BUCKETS_COLLECTOR_PATH, CLUSTER_USAGE_OBJECTS_COLLECTOR_PATH, DRIVE_API_LATENCY_MD,
    DRIVE_AVAILABILITY_ERRORS_MD, DRIVE_COUNT_MD, DRIVE_FREE_BYTES_MD, DRIVE_FREE_INODES_MD,
    DRIVE_HEALTH_MD, DRIVE_IO_ERRORS_MD, DRIVE_OFFLINE_COUNT_MD, DRIVE_ONLINE_COUNT_MD,
    DRIVE_PERC_UTIL_MD, DRIVE_READS_AWAIT_MD, DRIVE_READS_KB_PER_SEC_MD, DRIVE_READS_PER_SEC_MD,
    DRIVE_TIMEOUT_ERRORS_MD, DRIVE_TOTAL_BYTES_MD, DRIVE_TOTAL_INODES_MD, DRIVE_USED_BYTES_MD,
    DRIVE_USED_INODES_MD, DRIVE_WAITING_IOMD, DRIVE_WRITES_AWAIT_MD, DRIVE_WRITES_KB_PER_SEC_MD,
    DRIVE_WRITES_PER_SEC_MD, HEALTH_CAPACITY_RAW_FREE_BYTES_MD,
    HEALTH_CAPACITY_RAW_TOTAL_BYTES_MD, HEALTH_CAPACITY_USABLE_FREE_BYTES_MD,
    HEALTH_CAPACITY_USABLE_TOTAL_BYTES_MD, HEALTH_DRIVES_COUNT_MD, HEALTH_DRIVES_OFFLINE_COUNT_MD,
    HEALTH_DRIVES_ONLINE_COUNT_MD, HEALTH_NODES_OFFLINE_COUNT_MD, HEALTH_NODES_ONLINE_COUNT_MD, INTERNODE_DIALED_ERRORS_TOTAL_MD,
    INTERNODE_DIAL_AVG_TIME_NANOS_MD, INTERNODE_ERRORS_TOTAL_MD, INTERNODE_RECV_BYTES_TOTAL_MD,
    INTERNODE_SENT_BYTES_TOTAL_MD,
    MEM_AVAILABLE_MD, MEM_BUFFERS_MD, MEM_CACHE_MD, MEM_FREE_MD, MEM_SHARED_MD, MEM_TOTAL_MD,
    MEM_USED_MD, MEM_USED_PERC_MD,
    PROCESS_CPU_TOTAL_SECONDS_MD, PROCESS_FILE_DESCRIPTOR_LIMIT_TOTAL_MD,
    PROCESS_FILE_DESCRIPTOR_OPEN_TOTAL_MD, PROCESS_GO_ROUTINE_TOTAL_MD, PROCESS_IOR_CHAR_BYTES_MD,
    PROCESS_IOW_CHAR_BYTES_MD, PROCESS_IO_READ_BYTES_MD, PROCESS_IO_WRITE_BYTES_MD,
    PROCESS_LOCKS_READ_TOTAL_MD, PROCESS_LOCKS_WRITE_TOTAL_MD, PROCESS_RESIDENT_MEMORY_BYTES_MD,
    PROCESS_STARTTIME_SECONDS_MD, PROCESS_SYSCALL_READ_TOTAL_MD, PROCESS_SYSCALL_WRITE_TOTAL_MD,
    PROCESS_UPTIME_SECONDS_MD, PROCESS_VIRTUAL_MEMORY_BYTES_MD,
    PROCESS_VIRTUAL_MEMORY_MAX_BYTES_MD, SYSTEM_CPU_COLLECTOR_PATH, SYSTEM_DRIVE_COLLECTOR_PATH,
    SYSTEM_MEMORY_COLLECTOR_PATH, SYSTEM_NETWORK_INTERNODE_COLLECTOR_PATH,
    SYSTEM_PROCESS_COLLECTOR_PATH, SYS_CPU_AVG_IDLE_MD, SYS_CPU_AVG_IO_WAIT_MD, SYS_CPU_LOAD_MD,
    SYS_CPU_LOAD_PERC_MD, SYS_CPU_NICE_MD, SYS_CPU_STEAL_MD, SYS_CPU_SYSTEM_MD, SYS_CPU_USER_MD,
    USAGE_BUCKETS_COUNT_MD, USAGE_BUCKET_DELETE_MARKERS_COUNT_MD, USAGE_BUCKET_OBJECTS_TOTAL_MD,
    USAGE_BUCKET_OBJECT_SIZE_DISTRIBUTION_MD, USAGE_BUCKET_OBJECT_VERSION_COUNT_DISTRIBUTION_MD,
    USAGE_BUCKET_QUOTA_TOTAL_BYTES_MD, USAGE_BUCKET_TOTAL_BYTES_MD,
    USAGE_BUCKET_VERSIONS_COUNT_MD, USAGE_DELETE_MARKERS_COUNT_MD, USAGE_OBJECTS_COUNT_MD,
    USAGE_OBJECTS_DISTRIBUTION_MD, USAGE_SINCE_LAST_UPDATE_SECONDS_MD, USAGE_TOTAL_BYTES_MD,
    USAGE_VERSIONS_COUNT_MD, USAGE_VERSIONS_DISTRIBUTION_MD, join_loaders, load_cluster_usage_bucket_metrics,
    load_network_internode_metrics, load_process_metrics, new_metrics_group,
};
use s3lite_ctx::Ctx;

pub(super) fn system_network_internode_group(app: &'static AppState) -> MetricsGroup {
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

pub(super) fn system_memory_group() -> MetricsGroup {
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

pub(super) fn system_cpu_group(app: &'static AppState) -> MetricsGroup {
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

pub(super) fn system_process_group(app: &'static AppState) -> MetricsGroup {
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

pub(super) fn system_drive_group() -> MetricsGroup {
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

pub(super) fn cluster_health_group() -> MetricsGroup {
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

pub(super) fn cluster_usage_objects_group() -> MetricsGroup {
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

pub(super) fn cluster_usage_buckets_group(app: &'static AppState) -> MetricsGroup {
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
