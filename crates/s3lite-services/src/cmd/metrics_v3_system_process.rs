//! PORT OF go-src/cmd/metrics-v3-system-process.go (174 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use s3lite_ctx::Ctx;
use super::proc_self;
use std::sync::LazyLock;

pub const processLocksReadTotal: &str = "locks_read_total";
pub const processLocksWriteTotal: &str = "locks_write_total";
pub const processCPUTotalSeconds: &str = "cpu_total_seconds";
pub const processGoRoutineTotal: &str = "go_routine_total";
pub const processIORCharBytes: &str = "io_rchar_bytes";
pub const processIOReadBytes: &str = "io_read_bytes";
pub const processIOWCharBytes: &str = "io_wchar_bytes";
pub const processIOWriteBytes: &str = "io_write_bytes";
pub const processStartTimeSeconds: &str = "start_time_seconds";
pub const processUptimeSeconds: &str = "uptime_seconds";
pub const processFileDescriptorLimitTotal: &str = "file_descriptor_limit_total";
pub const processFileDescriptorOpenTotal: &str = "file_descriptor_open_total";
pub const processSyscallReadTotal: &str = "syscall_read_total";
pub const processSyscallWriteTotal: &str = "syscall_write_total";
pub const processResidentMemoryBytes: &str = "resident_memory_bytes";
pub const processVirtualMemoryBytes: &str = "virtual_memory_bytes";
pub const processVirtualMemoryMaxBytes: &str = "virtual_memory_max_bytes";

pub static processLocksReadTotalMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(processLocksReadTotal, "Number of current READ locks on this peer", &[]));
pub static processLocksWriteTotalMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(processLocksWriteTotal, "Number of current WRITE locks on this peer", &[]));
pub static processCPUTotalSecondsMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(processCPUTotalSeconds, "Total user and system CPU time spent in seconds", &[]));
pub static processGoRoutineTotalMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(processGoRoutineTotal, "Total number of go routines running", &[]));
pub static processIORCharBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(processIORCharBytes, "Total bytes read by the process from the underlying storage system including cache, /proc/[pid]/io rchar", &[]));
pub static processIOReadBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(processIOReadBytes, "Total bytes read by the process from the underlying storage system, /proc/[pid]/io read_bytes", &[]));
pub static processIOWCharBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(processIOWCharBytes, "Total bytes written by the process to the underlying storage system including page cache, /proc/[pid]/io wchar", &[]));
pub static processIOWriteBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(processIOWriteBytes, "Total bytes written by the process to the underlying storage system, /proc/[pid]/io write_bytes", &[]));
pub static processStarttimeSecondsMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(processStartTimeSeconds, "Start time for s3.lite process in seconds since Unix epoc", &[]));
pub static processUptimeSecondsMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(processUptimeSeconds, "Uptime for s3.lite process in seconds", &[]));
pub static processFileDescriptorLimitTotalMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(processFileDescriptorLimitTotal, "Limit on total number of open file descriptors for the s3.lite Server process", &[]));
pub static processFileDescriptorOpenTotalMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(processFileDescriptorOpenTotal, "Total number of open file descriptors by the s3.lite Server process", &[]));
pub static processSyscallReadTotalMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(processSyscallReadTotal, "Total read SysCalls to the kernel. /proc/[pid]/io syscr", &[]));
pub static processSyscallWriteTotalMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(processSyscallWriteTotal, "Total write SysCalls to the kernel. /proc/[pid]/io syscw", &[]));
pub static processResidentMemoryBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(processResidentMemoryBytes, "Resident memory size in bytes", &[]));
pub static processVirtualMemoryBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(processVirtualMemoryBytes, "Virtual memory size in bytes", &[]));
pub static processVirtualMemoryMaxBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(processVirtualMemoryMaxBytes, "Maximum virtual memory size in bytes", &[]));

pub fn loadProcStatMetrics(stat: &proc_self::ProcStat, m: &mut MetricValues) {
    if stat.cpu_seconds > 0.0 {
        m.Set(processCPUTotalSeconds, stat.cpu_seconds, &[]);
    }
    if stat.resident_bytes > 0 {
        m.Set(processResidentMemoryBytes, stat.resident_bytes as f64, &[]);
    }
    if stat.virtual_bytes > 0 {
        m.Set(processVirtualMemoryBytes, stat.virtual_bytes as f64, &[]);
    }
    if stat.start_time > 0.0 {
        m.Set(processStartTimeSeconds, stat.start_time, &[]);
    }
}

pub fn loadProcIOMetrics(io: &proc_self::ProcIo, m: &mut MetricValues) {
    for (name, v) in [
        (processIORCharBytes, io.rchar),
        (processIOReadBytes, io.read_bytes),
        (processIOWCharBytes, io.wchar),
        (processIOWriteBytes, io.write_bytes),
        (processSyscallReadTotal, io.syscr),
        (processSyscallWriteTotal, io.syscw),
    ] {
        if v > 0 {
            m.Set(name, v as f64, &[]);
        }
    }
}

pub fn loadProcFSMetrics(ctx: &Ctx, m: &mut MetricValues) {
    match proc_self::stat() {
        Err(err) => metricsLogIf(ctx, Some(&err), &[]),
        Ok(stat) => loadProcStatMetrics(&stat, m),
    }
    match proc_self::io() {
        Err(err) => metricsLogIf(ctx, Some(&err), &[]),
        Ok(io) => loadProcIOMetrics(&io, m),
    }
    match proc_self::limits() {
        Err(err) => metricsLogIf(ctx, Some(&err), &[]),
        Ok(l) => {
            if l.open_files > 0 {
                m.Set(processFileDescriptorLimitTotal, l.open_files as f64, &[]);
            }
            if l.address_space > 0 {
                m.Set(processVirtualMemoryMaxBytes, l.address_space as f64, &[]);
            }
        }
    }
    match proc_self::open_fds() {
        Err(err) => metricsLogIf(ctx, Some(&err), &[]),
        Ok(openFDs) => {
            if openFDs > 0 {
                m.Set(processFileDescriptorOpenTotal, openFDs as f64, &[]);
            }
        }
    }
}

/// loadProcessMetrics - `MetricsLoaderFn` for process metrics
pub fn loadProcessMetrics(app: &AppState, ctx: &Ctx, m: &mut MetricValues, c: &metricsCache) -> Result<()> {
    // TODO(port): runtime.NumGoroutine() has no Rust equivalent; use tokio task count if available
    m.Set(processGoRoutineTotal, tokio::runtime::Handle::try_current().map(|h| h.metrics().num_alive_tasks()).unwrap_or(0) as f64, &[]);

    if *app.life.boot_time != SystemTime::UNIX_EPOCH {
        m.Set(processUptimeSeconds, app.life.boot_time.elapsed().unwrap_or_default().as_secs_f64(), &[]);
    }

    if std::env::consts::OS != globalWindowsOSName && std::env::consts::OS != globalMacOSName {
        loadProcFSMetrics(ctx, m);
    }

    if app.rt.is_dist_erasure.load(std::sync::atomic::Ordering::SeqCst) {
        if let Some(lockServer) = app.infra.lock_server.read().as_ref() {
            let st = lockServer.stats();
            m.Set(processLocksReadTotal, st.Reads as f64, &[]);
            m.Set(processLocksWriteTotal, st.Writes as f64, &[]);
        }
    }
    Ok(())
}
