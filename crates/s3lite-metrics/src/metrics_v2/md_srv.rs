use crate::cmd::{
    AppState,
    BUCKET_HTTP_REQUESTS_DURATION, BUCKET_METRIC_NAMESPACE, CANCELED_TOTAL, CLUSTER_METRIC_NAMESPACE,
    COMMIT_INFO, COUNTER_METRIC, CPU_METRIC, ERRORS_TOTAL, EXPIRY_MISSED_FREE_VERSIONS, EXPIRY_MISSED_TASKS,
    EXPIRY_MISSED_TIER_JOURNAL_TASKS, EXPIRY_NUM_WORKERS, EXPIRY_PENDING_TASKS,
    FILE_DESCRIPTOR_SUBSYSTEM, GAUGE_METRIC, RUNTIME_TASKS,
    HEAL_METRIC_NAMESPACE, HEAL_TOTAL, HTTP_REQUESTS_DURATION,
    ILM_SUBSYSTEM, INFLIGHT_TOTAL, INVALID_TOTAL,
    IO_SUBSYSTEM, IlmState, LAST_ACTIVITY_TIME, LIMIT_TOTAL, LifeState, MEMORY, MetricDescription, MetricV2, MetricsGroupV2, NODES_SUBSYSTEM,
    NODE_METRIC_NAMESPACE, OBJECTS_SUBSYSTEM,
    OFFLINE_TOTAL, ONLINE_TOTAL, OPEN_TOTAL, PROCESS_SUBSYSTEM, RCHAR_BYTES, READ_BYTES, READ_TOTAL,
    REQUESTS_REJECTED_SUBSYSTEM, REQUESTS_SUBSYSTEM,
    S3_METRIC_NAMESPACE, SOFTWARE_SUBSYSTEM, SRV_METRIC_NAMESPACE,
    START_TIME_METRIC, SYS_CALL_SUBSYSTEM, TIMESTAMP_TOTAL, TIME_SUBSYSTEM, TOTAL_METRIC, TRANSITION_ACTIVE_TASKS,
    TRANSITION_MISSED_TASKS, TRANSITION_PENDING_TASKS, TTFB_DISTRIBUTION, TTFB_SUBSYSTEM, UP_TIME,
    VERSION_INFO, VIRTUAL_MEMORY, WCHAR_BYTES, WRITE_BYTES, WRITE_TOTAL,
    get_histogram_metrics, internal_log_once_if,
    proc_self,
};
use std::sync::Arc;
use std::time::Duration;
use std::borrow::Cow;
use anyhow::Result;
use s3lite_ctx::Ctx;

pub fn get_s3_rejected_timestamp_requests_total_md() -> MetricDescription {
    MetricDescription::new(S3_METRIC_NAMESPACE.get().into(), REQUESTS_REJECTED_SUBSYSTEM, TIMESTAMP_TOTAL, "Total number of S3 requests rejected for invalid timestamp".to_string(), COUNTER_METRIC)
}

pub fn get_s3_rejected_invalid_requests_total_md() -> MetricDescription {
    MetricDescription::new(S3_METRIC_NAMESPACE.get().into(), REQUESTS_REJECTED_SUBSYSTEM, INVALID_TOTAL, "Total number of invalid S3 requests".to_string(), COUNTER_METRIC)
}

pub fn get_heal_objects_total_md() -> MetricDescription {
    MetricDescription::new(HEAL_METRIC_NAMESPACE.get().into(), OBJECTS_SUBSYSTEM, TOTAL_METRIC, "Objects scanned since server uptime".to_string(), COUNTER_METRIC)
}

pub fn get_heal_objects_heal_total_md() -> MetricDescription {
    MetricDescription::new(HEAL_METRIC_NAMESPACE.get().into(), OBJECTS_SUBSYSTEM, HEAL_TOTAL, "Objects healed since server uptime".to_string(), COUNTER_METRIC)
}

pub fn get_heal_objects_fail_total_md() -> MetricDescription {
    MetricDescription::new(HEAL_METRIC_NAMESPACE.get().into(), OBJECTS_SUBSYSTEM, ERRORS_TOTAL, "Objects with healing failed since server uptime".to_string(), COUNTER_METRIC)
}

pub fn get_heal_last_activity_time_md() -> MetricDescription {
    MetricDescription::new(HEAL_METRIC_NAMESPACE.get().into(), TIME_SUBSYSTEM, LAST_ACTIVITY_TIME, "Time elapsed (in nano seconds) since last self healing activity".to_string(), GAUGE_METRIC)
}

pub fn get_node_online_total_md() -> MetricDescription {
    MetricDescription::new(CLUSTER_METRIC_NAMESPACE.get().into(), NODES_SUBSYSTEM, ONLINE_TOTAL, "Total number of s3.lite nodes online".to_string(), GAUGE_METRIC)
}

pub fn get_node_offline_total_md() -> MetricDescription {
    MetricDescription::new(CLUSTER_METRIC_NAMESPACE.get().into(), NODES_SUBSYSTEM, OFFLINE_TOTAL, "Total number of s3.lite nodes offline".to_string(), GAUGE_METRIC)
}

pub fn get_srv_version_md() -> MetricDescription {
    MetricDescription::new(SRV_METRIC_NAMESPACE.get().into(), SOFTWARE_SUBSYSTEM, VERSION_INFO, "s3.lite Release tag for the server".to_string(), GAUGE_METRIC)
}

pub fn get_srv_commit_md() -> MetricDescription {
    MetricDescription::new(SRV_METRIC_NAMESPACE.get().into(), SOFTWARE_SUBSYSTEM, COMMIT_INFO, "Git commit hash for the s3.lite release".to_string(), GAUGE_METRIC)
}

pub fn get_s3_ttfb_distribution_md() -> MetricDescription {
    MetricDescription::new(S3_METRIC_NAMESPACE.get().into(), TTFB_SUBSYSTEM, TTFB_DISTRIBUTION, "Distribution of time to first byte across API calls".to_string(), GAUGE_METRIC)
}

pub fn get_bucket_ttfb_distribution_md() -> MetricDescription {
    MetricDescription::new(BUCKET_METRIC_NAMESPACE.get().into(), TTFB_SUBSYSTEM, TTFB_DISTRIBUTION, "Distribution of time to first byte across API calls per bucket".to_string(), GAUGE_METRIC)
}

pub fn get_srv_fd_open_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), FILE_DESCRIPTOR_SUBSYSTEM, OPEN_TOTAL, "Total number of open file descriptors by the s3.lite Server process".to_string(), GAUGE_METRIC)
}

pub fn get_srv_fd_limit_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), FILE_DESCRIPTOR_SUBSYSTEM, LIMIT_TOTAL, "Limit on total number of open file descriptors for the s3.lite Server process".to_string(), GAUGE_METRIC)
}

pub fn get_srv_process_io_write_bytes_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), IO_SUBSYSTEM, WRITE_BYTES, "Total bytes written by the process to the underlying storage system, /proc/[pid]/io write_bytes".to_string(), COUNTER_METRIC)
}

pub fn get_srv_process_io_read_bytes_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), IO_SUBSYSTEM, READ_BYTES, "Total bytes read by the process from the underlying storage system, /proc/[pid]/io read_bytes".to_string(), COUNTER_METRIC)
}

pub fn get_srv_process_io_write_cached_bytes_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), IO_SUBSYSTEM, WCHAR_BYTES, "Total bytes written by the process to the underlying storage system including page cache, /proc/[pid]/io wchar".to_string(), COUNTER_METRIC)
}

pub fn get_srv_process_io_read_cached_bytes_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), IO_SUBSYSTEM, RCHAR_BYTES, "Total bytes read by the process from the underlying storage system including cache, /proc/[pid]/io rchar".to_string(), COUNTER_METRIC)
}

pub fn get_srv_process_sys_call_rmd() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), SYS_CALL_SUBSYSTEM, READ_TOTAL, "Total read SysCalls to the kernel. /proc/[pid]/io syscr".to_string(), COUNTER_METRIC)
}

pub fn get_srv_process_sys_call_wmd() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), SYS_CALL_SUBSYSTEM, WRITE_TOTAL, "Total write SysCalls to the kernel. /proc/[pid]/io syscw".to_string(), COUNTER_METRIC)
}

pub fn get_srv_task_count_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), RUNTIME_TASKS, TOTAL_METRIC, "Total number of go routines running".to_string(), GAUGE_METRIC)
}

pub fn get_srv_process_start_time_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), PROCESS_SUBSYSTEM, START_TIME_METRIC, "Start time for s3.lite process per node, time in seconds since Unix epoc".to_string(), GAUGE_METRIC)
}

pub fn get_srv_process_uptime_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), PROCESS_SUBSYSTEM, UP_TIME, "Uptime for s3.lite process per node in seconds".to_string(), GAUGE_METRIC)
}

pub fn get_srv_process_resident_memory() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), PROCESS_SUBSYSTEM, MEMORY, "Resident memory size in bytes".to_string(), GAUGE_METRIC)
}

pub fn get_srv_process_virtual_memory() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), PROCESS_SUBSYSTEM, VIRTUAL_MEMORY, "Virtual memory size in bytes".to_string(), GAUGE_METRIC)
}

pub fn get_srv_process_cpu_time() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), PROCESS_SUBSYSTEM, CPU_METRIC, "Total user and system CPU time spent in seconds".to_string(), COUNTER_METRIC)
}

/// The metrics of this process: each is reported once its source has a value.
fn process_metrics(life: &LifeState, stat: &proc_self::ProcStat) -> Vec<MetricV2> {
    let open_fds = proc_self::open_fds().unwrap_or_default();
    let limits = proc_self::limits().unwrap_or_default();
    let io = proc_self::io().unwrap_or_default();
    let uptime = life.boot_time.elapsed().unwrap_or_default().as_secs_f64();
    let candidates = [
        (open_fds > 0, get_srv_fd_open_md(), open_fds as f64),
        (limits.open_files > 0, get_srv_fd_limit_md(), limits.open_files as f64),
        (io.syscr > 0, get_srv_process_sys_call_rmd(), io.syscr as f64),
        (io.syscw > 0, get_srv_process_sys_call_wmd(), io.syscw as f64),
        (io.read_bytes > 0, get_srv_process_io_read_bytes_md(), io.read_bytes as f64),
        (io.write_bytes > 0, get_srv_process_io_write_bytes_md(), io.write_bytes as f64),
        (io.rchar > 0, get_srv_process_io_read_cached_bytes_md(), io.rchar as f64),
        (io.wchar > 0, get_srv_process_io_write_cached_bytes_md(), io.wchar as f64),
        (stat.start_time > 0.0, get_srv_process_start_time_md(), stat.start_time),
        (true, get_srv_process_uptime_md(), uptime),
        (stat.resident_bytes > 0, get_srv_process_resident_memory(), stat.resident_bytes as f64),
        (stat.virtual_bytes > 0, get_srv_process_virtual_memory(), stat.virtual_bytes as f64),
        (stat.cpu_seconds > 0.0, get_srv_process_cpu_time(), stat.cpu_seconds),
    ];
    candidates.into_iter().filter(|(present, _, _)| *present).map(|(_, description, value)| MetricV2::of(description, value)).collect()
}

pub fn get_srv_proc_metrics(app: &'static AppState) -> Arc<MetricsGroupV2> {
    let mut group = MetricsGroupV2 {
        cache_interval: Duration::from_secs(10),
        ..Default::default()
    };
    group.register_read(app, move |ctx: Ctx| async move { process_metrics_or_log(app, &ctx, proc_self::stat()) });
    Arc::new(group)
}

/// The metrics of this process given its stat; when /proc could not be read, nothing and the reason in the log.
pub(super) fn process_metrics_or_log(app: &AppState, ctx: &Ctx, stat: Result<proc_self::ProcStat>) -> Vec<MetricV2> {
    match stat {
        Ok(stat) => process_metrics(&app.life, &stat),
        Err(error) => {
            internal_log_once_if(ctx, error, NODE_METRIC_NAMESPACE.get(), &[]);
            Vec::new()
        }
    }
}

pub fn get_runtime_task_metrics(app: &'static AppState) -> Arc<MetricsGroupV2> {
    let mut mg = MetricsGroupV2 {
        cache_interval: Duration::from_secs(10),
        ..Default::default()
    };
    mg.register_read(app, move |_ctx: Ctx| async move {
        let mut metrics: Vec<MetricV2> = Vec::new();
        metrics.push(MetricV2::of(get_srv_task_count_md(), tokio::runtime::Handle::try_current().map_or(1, |handle| handle.metrics().num_alive_tasks() + 1) as f64));
        metrics
    });
    Arc::new(mg)
}

pub fn get_bucket_ttfb_metric(app: &'static AppState) -> Arc<MetricsGroupV2> {
    let mut mg = MetricsGroupV2 {
        cache_interval: Duration::from_secs(10),
        ..Default::default()
    };
    mg.register_read(app, move |_ctx: Ctx| async move {
        get_histogram_metrics(&BUCKET_HTTP_REQUESTS_DURATION,
            get_bucket_ttfb_distribution_md(), true, true)
    });
    Arc::new(mg)
}

pub fn get_s3_ttfb_metric(app: &'static AppState) -> Arc<MetricsGroupV2> {
    let mut mg = MetricsGroupV2 {
        cache_interval: Duration::from_secs(10),
        ..Default::default()
    };
    mg.register_read(app, move |_ctx: Ctx| async move {
        get_histogram_metrics(&HTTP_REQUESTS_DURATION,
            get_s3_ttfb_distribution_md(), true, true)
    });
    Arc::new(mg)
}

pub fn get_tier_metrics(app: &'static AppState) -> Arc<MetricsGroupV2> {
    let mut mg = MetricsGroupV2 {
        cache_interval: Duration::from_secs(10),
        ..Default::default()
    };
    mg.register_read(app, move |_ctx: Ctx| async move {
        return app.tiers.tier_metrics.report().await;
    });
    Arc::new(mg)
}

pub fn get_transition_pending_tasks_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), ILM_SUBSYSTEM, Cow::Borrowed(TRANSITION_PENDING_TASKS), "Number of pending ILM transition tasks in the queue".to_string(), GAUGE_METRIC)
}

pub fn get_transition_active_tasks_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), ILM_SUBSYSTEM, Cow::Borrowed(TRANSITION_ACTIVE_TASKS), "Number of active ILM transition tasks".to_string(), GAUGE_METRIC)
}

pub fn get_transition_missed_tasks_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), ILM_SUBSYSTEM, TRANSITION_MISSED_TASKS, "Number of missed immediate ILM transition tasks".to_string(), GAUGE_METRIC)
}

pub fn get_expiry_pending_tasks_md() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), ILM_SUBSYSTEM, Cow::Borrowed(EXPIRY_PENDING_TASKS), "Number of pending ILM expiry tasks in the queue".to_string(), GAUGE_METRIC)
}

pub fn get_bucket_s3_requests_in_flight_md() -> MetricDescription {
    MetricDescription::new(BUCKET_METRIC_NAMESPACE.get().into(), REQUESTS_SUBSYSTEM, INFLIGHT_TOTAL, "Total number of S3 requests currently in flight on a bucket".to_string(), GAUGE_METRIC)
}

pub fn get_bucket_s3_requests_total_md() -> MetricDescription {
    MetricDescription::new(BUCKET_METRIC_NAMESPACE.get().into(), REQUESTS_SUBSYSTEM, TOTAL_METRIC, "Total number of S3 requests on a bucket".to_string(), COUNTER_METRIC)
}

pub fn get_bucket_s3_requests4xx_errors_md() -> MetricDescription {
    MetricDescription::new(BUCKET_METRIC_NAMESPACE.get().into(), REQUESTS_SUBSYSTEM, Cow::Owned(format!("4xx_{ERRORS_TOTAL}")), "Total number of S3 requests with (4xx) errors on a bucket".to_string(), COUNTER_METRIC)
}

pub fn get_bucket_s3_requests5xx_errors_md() -> MetricDescription {
    MetricDescription::new(BUCKET_METRIC_NAMESPACE.get().into(), REQUESTS_SUBSYSTEM, Cow::Owned(format!("5xx_{ERRORS_TOTAL}")), "Total number of S3 requests with (5xx) errors on a bucket".to_string(), COUNTER_METRIC)
}

pub fn get_bucket_s3_requests_canceled_md() -> MetricDescription {
    MetricDescription::new(BUCKET_METRIC_NAMESPACE.get().into(), REQUESTS_SUBSYSTEM, CANCELED_TOTAL, "Total number of S3 requests that were canceled from the client while processing on a bucket".to_string(), COUNTER_METRIC)
}

/// The expiry metrics: all zero until the expiry state is up.
pub(super) fn expiry_metrics(ilm: &IlmState) -> Vec<MetricV2> {
    let descriptions = [
        get_expiry_pending_tasks_md(),
        MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), ILM_SUBSYSTEM, EXPIRY_MISSED_TASKS, "Number of object version expiry missed due to busy system", COUNTER_METRIC),
        MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), ILM_SUBSYSTEM, EXPIRY_MISSED_FREE_VERSIONS, "Number of free versions expiry missed due to busy system", COUNTER_METRIC),
        MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), ILM_SUBSYSTEM, EXPIRY_MISSED_TIER_JOURNAL_TASKS, "Number of tier journal entries cleanup missed due to busy system", COUNTER_METRIC),
        MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), ILM_SUBSYSTEM, EXPIRY_NUM_WORKERS, "Number of workers expiring object versions currently", GAUGE_METRIC),
    ];
    let values = ilm.expiry_state.as_ref().map_or([0.0; 5], |state| {
        let figures = state.figures();
        [figures.pending_tasks as f64, figures.missed_tasks as f64, figures.missed_free_versions as f64, figures.missed_tier_journal_tasks as f64, figures.workers as f64]
    });
    descriptions.into_iter().zip(values).map(|(description, value)| MetricV2::of(description, value)).collect()
}
