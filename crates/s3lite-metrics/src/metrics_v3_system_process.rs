//! PORT OF go-src/cmd/metrics-v3-system-process.go (174 lines)
#![warn(unused_must_use)]

use s3lite_service_core::cmd::InfraState;
use s3lite_service_core::cmd::LifeState;
use s3lite_service_core::cmd::RuntimeState;
use s3lite_service_core::cmd::AppState;
use s3lite_service_core::cmd::MetricDescriptor;
use s3lite_service_core::cmd::MetricValues;
use s3lite_service_core::cmd::MetricsCache;
use anyhow::Result;
use s3lite_service_core::cmd::metrics_log_if;
use s3lite_service_core::cmd::new_counter_md;
use s3lite_service_core::cmd::new_gauge_md;
use s3lite_ctx::Ctx;
use s3lite_service_core::cmd::proc_self;
use std::sync::LazyLock;

pub(crate) const PROCESS_LOCKS_READ_TOTAL: &str = "locks_read_total";
pub(crate) const PROCESS_LOCKS_WRITE_TOTAL: &str = "locks_write_total";
pub(crate) const PROCESS_CPU_TOTAL_SECONDS: &str = "cpu_total_seconds";
pub(crate) const PROCESS_GO_ROUTINE_TOTAL: &str = "go_routine_total";
pub(crate) const PROCESS_IOR_CHAR_BYTES: &str = "io_rchar_bytes";
pub(crate) const PROCESS_IO_READ_BYTES: &str = "io_read_bytes";
pub(crate) const PROCESS_IOW_CHAR_BYTES: &str = "io_wchar_bytes";
pub(crate) const PROCESS_IO_WRITE_BYTES: &str = "io_write_bytes";
pub(crate) const PROCESS_START_TIME_SECONDS: &str = "start_time_seconds";
pub(crate) const PROCESS_UPTIME_SECONDS: &str = "uptime_seconds";
pub(crate) const PROCESS_FILE_DESCRIPTOR_LIMIT_TOTAL: &str = "file_descriptor_limit_total";
pub(crate) const PROCESS_FILE_DESCRIPTOR_OPEN_TOTAL: &str = "file_descriptor_open_total";
pub(crate) const PROCESS_SYSCALL_READ_TOTAL: &str = "syscall_read_total";
pub(crate) const PROCESS_SYSCALL_WRITE_TOTAL: &str = "syscall_write_total";
pub(crate) const PROCESS_RESIDENT_MEMORY_BYTES: &str = "resident_memory_bytes";
pub(crate) const PROCESS_VIRTUAL_MEMORY_BYTES: &str = "virtual_memory_bytes";
pub(crate) const PROCESS_VIRTUAL_MEMORY_MAX_BYTES: &str = "virtual_memory_max_bytes";

pub(crate) static PROCESS_LOCKS_READ_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(PROCESS_LOCKS_READ_TOTAL, "Number of current READ locks on this peer", &[]));
pub(crate) static PROCESS_LOCKS_WRITE_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(PROCESS_LOCKS_WRITE_TOTAL, "Number of current WRITE locks on this peer", &[]));
pub(crate) static PROCESS_CPU_TOTAL_SECONDS_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(PROCESS_CPU_TOTAL_SECONDS, "Total user and system CPU time spent in seconds", &[]));
pub(crate) static PROCESS_GO_ROUTINE_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(PROCESS_GO_ROUTINE_TOTAL, "Total number of go routines running", &[]));
pub(crate) static PROCESS_IOR_CHAR_BYTES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(PROCESS_IOR_CHAR_BYTES, "Total bytes read by the process from the underlying storage system including cache, /proc/[pid]/io rchar", &[]));
pub(crate) static PROCESS_IO_READ_BYTES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(PROCESS_IO_READ_BYTES, "Total bytes read by the process from the underlying storage system, /proc/[pid]/io read_bytes", &[]));
pub(crate) static PROCESS_IOW_CHAR_BYTES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(PROCESS_IOW_CHAR_BYTES, "Total bytes written by the process to the underlying storage system including page cache, /proc/[pid]/io wchar", &[]));
pub(crate) static PROCESS_IO_WRITE_BYTES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(PROCESS_IO_WRITE_BYTES, "Total bytes written by the process to the underlying storage system, /proc/[pid]/io write_bytes", &[]));
pub(crate) static PROCESS_STARTTIME_SECONDS_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(PROCESS_START_TIME_SECONDS, "Start time for s3.lite process in seconds since Unix epoc", &[]));
pub(crate) static PROCESS_UPTIME_SECONDS_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(PROCESS_UPTIME_SECONDS, "Uptime for s3.lite process in seconds", &[]));
pub(crate) static PROCESS_FILE_DESCRIPTOR_LIMIT_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(PROCESS_FILE_DESCRIPTOR_LIMIT_TOTAL, "Limit on total number of open file descriptors for the s3.lite Server process", &[]));
pub(crate) static PROCESS_FILE_DESCRIPTOR_OPEN_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(PROCESS_FILE_DESCRIPTOR_OPEN_TOTAL, "Total number of open file descriptors by the s3.lite Server process", &[]));
pub(crate) static PROCESS_SYSCALL_READ_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(PROCESS_SYSCALL_READ_TOTAL, "Total read SysCalls to the kernel. /proc/[pid]/io syscr", &[]));
pub(crate) static PROCESS_SYSCALL_WRITE_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(PROCESS_SYSCALL_WRITE_TOTAL, "Total write SysCalls to the kernel. /proc/[pid]/io syscw", &[]));
pub(crate) static PROCESS_RESIDENT_MEMORY_BYTES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(PROCESS_RESIDENT_MEMORY_BYTES, "Resident memory size in bytes", &[]));
pub(crate) static PROCESS_VIRTUAL_MEMORY_BYTES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(PROCESS_VIRTUAL_MEMORY_BYTES, "Virtual memory size in bytes", &[]));
pub(crate) static PROCESS_VIRTUAL_MEMORY_MAX_BYTES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(PROCESS_VIRTUAL_MEMORY_MAX_BYTES, "Maximum virtual memory size in bytes", &[]));

pub(crate) fn load_proc_stat_metrics(stat: &proc_self::ProcStat, metrics: &mut MetricValues) {
    if stat.cpu_seconds > 0.0 {
        metrics.set(PROCESS_CPU_TOTAL_SECONDS, stat.cpu_seconds, &[]);
    }
    if stat.resident_bytes > 0 {
        metrics.set(PROCESS_RESIDENT_MEMORY_BYTES, stat.resident_bytes as f64, &[]);
    }
    if stat.virtual_bytes > 0 {
        metrics.set(PROCESS_VIRTUAL_MEMORY_BYTES, stat.virtual_bytes as f64, &[]);
    }
    if stat.start_time > 0.0 {
        metrics.set(PROCESS_START_TIME_SECONDS, stat.start_time, &[]);
    }
}

pub(crate) fn load_proc_io_metrics(io: &proc_self::ProcIo, metrics: &mut MetricValues) {
    for (name, value) in [
        (PROCESS_IOR_CHAR_BYTES, io.rchar),
        (PROCESS_IO_READ_BYTES, io.read_bytes),
        (PROCESS_IOW_CHAR_BYTES, io.wchar),
        (PROCESS_IO_WRITE_BYTES, io.write_bytes),
        (PROCESS_SYSCALL_READ_TOTAL, io.syscr),
        (PROCESS_SYSCALL_WRITE_TOTAL, io.syscw),
    ] {
        if value > 0 {
            metrics.set(name, value as f64, &[]);
        }
    }
}

pub(crate) fn load_proc_fs_metrics(ctx: &Ctx, metrics: &mut MetricValues) {
    load_or_log(ctx, proc_self::stat(), |stat| load_proc_stat_metrics(&stat, metrics));
    load_or_log(ctx, proc_self::io(), |io| load_proc_io_metrics(&io, metrics));
    load_or_log(ctx, proc_self::limits(), |limits| load_proc_limit_metrics(&limits, metrics));
    load_or_log(ctx, proc_self::open_fds(), |open_fds| load_proc_open_fds_metrics(open_fds, metrics));
}

pub(crate) fn load_proc_open_fds_metrics(open_fds: usize, metrics: &mut MetricValues) {
    if open_fds > 0 {
        metrics.set(PROCESS_FILE_DESCRIPTOR_OPEN_TOTAL, open_fds as f64, &[]);
    }
}

/// Hands what /proc said to `load`; when it could not be read, logs why.
fn load_or_log<T>(ctx: &Ctx, read: Result<T>, load: impl FnOnce(T)) {
    match read {
        Err(error) => metrics_log_if(ctx, Some(&error), &[]),
        Ok(value) => load(value),
    }
}

pub(crate) fn load_proc_limit_metrics(limits: &proc_self::ProcLimits, metrics: &mut MetricValues) {
    if limits.open_files > 0 {
        metrics.set(PROCESS_FILE_DESCRIPTOR_LIMIT_TOTAL, limits.open_files as f64, &[]);
    }
    if limits.address_space > 0 {
        metrics.set(PROCESS_VIRTUAL_MEMORY_MAX_BYTES, limits.address_space as f64, &[]);
    }
}

/// loadProcessMetrics - `MetricsLoaderFn` for process metrics
pub(crate) fn load_process_metrics(infra: &InfraState, life: &LifeState, rt: &RuntimeState, ctx: &Ctx, metrics: &mut MetricValues, _c: &MetricsCache) -> Result<()> {
    // TODO(port): runtime.NumGoroutine() has no Rust equivalent; use tokio task count if available
    metrics.set(PROCESS_GO_ROUTINE_TOTAL, tokio::runtime::Handle::try_current().map_or(0, |handle| handle.metrics().num_alive_tasks()) as f64, &[]);

    metrics.set(PROCESS_UPTIME_SECONDS, life.boot_time.elapsed().unwrap_or_default().as_secs_f64(), &[]);

    load_proc_fs_metrics(ctx, metrics);

    if rt.is_dist_erasure.load(std::sync::atomic::Ordering::SeqCst)
        && let Some(lock_server) = infra.lock_server.read().as_ref() {
            let state = lock_server.stats();
            metrics.set(PROCESS_LOCKS_READ_TOTAL, state.reads as f64, &[]);
            metrics.set(PROCESS_LOCKS_WRITE_TOTAL, state.writes as f64, &[]);
        }
    Ok(())
}

#[cfg(test)]
mod tests;
