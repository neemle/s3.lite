//! PORT OF go-src/cmd/metrics-v3-system-process.go (174 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::vendor::context::Context;
use crate::vendor::procfs;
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

pub fn loadProcStatMetrics(ctx: &Context, stat: &procfs::ProcStat, m: &mut MetricValues) {
    if stat.CPUTime() > 0.0 {
        m.Set(processCPUTotalSeconds, stat.CPUTime() as f64, &[]);
    }

    if stat.ResidentMemory() > 0 {
        m.Set(processResidentMemoryBytes, stat.ResidentMemory() as f64, &[]);
    }

    if stat.VirtualMemory() > 0 {
        m.Set(processVirtualMemoryBytes, stat.VirtualMemory() as f64, &[]);
    }

    match stat.StartTime() {
        Err(err) => {
            metricsLogIf(ctx, Some(&err), &[]);
        }
        Ok(startTime_) => {
            if startTime_ > 0.0 {
                m.Set(processStartTimeSeconds, startTime_ as f64, &[]);
            }
        }
    }
}

pub fn loadProcIOMetrics(ctx: &Context, io: &procfs::ProcIO, m: &mut MetricValues) {
    if io.RChar > 0 {
        m.Set(processIORCharBytes, io.RChar as f64, &[]);
    }

    if io.ReadBytes > 0 {
        m.Set(processIOReadBytes, io.ReadBytes as f64, &[]);
    }

    if io.WChar > 0 {
        m.Set(processIOWCharBytes, io.WChar as f64, &[]);
    }

    if io.WriteBytes > 0 {
        m.Set(processIOWriteBytes, io.WriteBytes as f64, &[]);
    }

    if io.SyscR > 0 {
        m.Set(processSyscallReadTotal, io.SyscR as f64, &[]);
    }

    if io.SyscW > 0 {
        m.Set(processSyscallWriteTotal, io.SyscW as f64, &[]);
    }
}

pub fn loadProcFSMetrics(ctx: &Context, p: &procfs::Proc, m: &mut MetricValues) {
    match p.Stat() {
        Err(err) => {
            metricsLogIf(ctx, Some(&err), &[]);
        }
        Ok(stat) => {
            loadProcStatMetrics(ctx, &stat, m);
        }
    }

    match p.IO() {
        Err(err) => {
            metricsLogIf(ctx, Some(&err), &[]);
        }
        Ok(io) => {
            loadProcIOMetrics(ctx, &io, m);
        }
    }

    match p.Limits() {
        Err(err) => {
            metricsLogIf(ctx, Some(&err), &[]);
        }
        Ok(l) => {
            if l.OpenFiles > 0 {
                m.Set(processFileDescriptorLimitTotal, l.OpenFiles as f64, &[]);
            }

            if l.AddressSpace > 0 {
                m.Set(processVirtualMemoryMaxBytes, l.AddressSpace as f64, &[]);
            }
        }
    }

    match p.FileDescriptorsLen() {
        Err(err) => {
            metricsLogIf(ctx, Some(&err), &[]);
        }
        Ok(openFDs) => {
            if openFDs > 0 {
                m.Set(processFileDescriptorOpenTotal, openFDs as f64, &[]);
            }
        }
    }
}

/// loadProcessMetrics - `MetricsLoaderFn` for process metrics
pub fn loadProcessMetrics(ctx: &Context, m: &mut MetricValues, c: &metricsCache) -> Result<()> {
    // TODO(port): runtime.NumGoroutine() has no Rust equivalent; use tokio task count if available
    m.Set(processGoRoutineTotal, tokio::runtime::Handle::try_current().map(|h| h.metrics().num_alive_tasks()).unwrap_or(0) as f64, &[]);

    if *globalBootTime != SystemTime::UNIX_EPOCH {
        m.Set(processUptimeSeconds, globalBootTime.elapsed().unwrap_or_default().as_secs_f64(), &[]);
    }

    if std::env::consts::OS != globalWindowsOSName && std::env::consts::OS != globalMacOSName {
        match procfs::Self_() {
            Err(err) => {
                metricsLogIf(ctx, Some(&err), &[]);
            }
            Ok(p) => {
                loadProcFSMetrics(ctx, &p, m);
            }
        }
    }

    if globalIsDistErasure.load(std::sync::atomic::Ordering::SeqCst) {
        if let Some(lockServer) = globalLockServer.read().as_ref() {
            let st = lockServer.stats();
            m.Set(processLocksReadTotal, st.Reads as f64, &[]);
            m.Set(processLocksWriteTotal, st.Writes as f64, &[]);
        }
    }
    Ok(())
}
