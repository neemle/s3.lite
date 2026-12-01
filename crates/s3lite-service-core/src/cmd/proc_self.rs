//! Process metrics of the running server read from /proc/self (Linux): open file
//! descriptors, soft limits, I/O counters and the CPU/memory figures of the stat file, on top of the `procfs` crate.
#![warn(unused_must_use)]
use anyhow::Result;

/// Counters of /proc/self/io.
#[derive(Debug, Clone, Copy, Default)]
pub struct ProcIo {
    pub rchar: u64,
    pub wchar: u64,
    pub syscr: u64,
    pub syscw: u64,
    pub read_bytes: u64,
    pub write_bytes: u64,
}

/// Soft limits of /proc/self/limits (`u64::MAX` is "unlimited").
#[derive(Debug, Clone, Copy, Default)]
pub struct ProcLimits {
    pub open_files: u64,
    pub address_space: u64,
}

/// Figures of /proc/self/stat in SI units.
#[derive(Debug, Clone, Copy, Default)]
pub struct ProcStat {
    pub cpu_seconds: f64,
    pub resident_bytes: u64,
    pub virtual_bytes: u64,
    /// Unix timestamp of the process start in seconds.
    pub start_time: f64,
}

mod imp {
    use super::*;
    use procfs::process::{Limit, LimitValue, Process};

    fn soft(l: &Limit) -> u64 {
        match l.soft_limit {
            LimitValue::Unlimited => u64::MAX,
            LimitValue::Value(v) => v,
        }
    }

    pub fn open_fds() -> Result<usize> {
        Process::myself().and_then(|process| process.fd_count()).map_err(anyhow::Error::from)
    }

    pub fn io() -> Result<ProcIo> {
        Process::myself().and_then(|process| process.io()).map_err(anyhow::Error::from).map(|io| ProcIo {
            rchar: io.rchar,
            wchar: io.wchar,
            syscr: io.syscr,
            syscw: io.syscw,
            read_bytes: io.read_bytes,
            write_bytes: io.write_bytes,
        })
    }

    pub fn limits() -> Result<ProcLimits> {
        Process::myself().and_then(|process| process.limits()).map_err(anyhow::Error::from).map(|l| ProcLimits { open_files: soft(&l.max_open_files), address_space: soft(&l.max_address_space) })
    }

    pub fn stat() -> Result<ProcStat> {
        let ticks = procfs::ticks_per_second() as f64;
        Process::myself().and_then(|process| process.stat()).map_err(anyhow::Error::from).and_then(|state| {
            procfs::boot_time_secs().map_err(anyhow::Error::from).map(|boot| ProcStat {
                cpu_seconds: (state.utime + state.stime) as f64 / ticks,
                resident_bytes: state.rss.saturating_mul(procfs::page_size()),
                virtual_bytes: state.vsize,
                start_time: boot as f64 + state.starttime as f64 / ticks,
            })
        })
    }
}

/// Number of open file descriptors of this process.
pub fn open_fds() -> Result<usize> {
    imp::open_fds()
}

/// I/O counters of this process.
pub fn io() -> Result<ProcIo> {
    imp::io()
}

/// Soft resource limits of this process.
pub fn limits() -> Result<ProcLimits> {
    imp::limits()
}

/// CPU, memory and start time of this process.
pub fn stat() -> Result<ProcStat> {
    imp::stat()
}

#[cfg(all(test, target_os = "linux"))]
#[path = "proc_self_tests.rs"]
mod proc_self_tests;
