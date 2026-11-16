//! Process metrics of the running server read from /proc/self (Linux; other systems report an error): open file
//! descriptors, soft limits, I/O counters and the CPU/memory figures of the stat file, on top of the `procfs` crate.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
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

#[cfg(target_os = "linux")]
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
        Ok(Process::myself()?.fd_count()?)
    }

    pub fn io() -> Result<ProcIo> {
        let io = Process::myself()?.io()?;
        Ok(ProcIo {
            rchar: io.rchar,
            wchar: io.wchar,
            syscr: io.syscr,
            syscw: io.syscw,
            read_bytes: io.read_bytes,
            write_bytes: io.write_bytes,
        })
    }

    pub fn limits() -> Result<ProcLimits> {
        let l = Process::myself()?.limits()?;
        Ok(ProcLimits { open_files: soft(&l.max_open_files), address_space: soft(&l.max_address_space) })
    }

    pub fn stat() -> Result<ProcStat> {
        let st = Process::myself()?.stat()?;
        let ticks = procfs::ticks_per_second() as f64;
        Ok(ProcStat {
            cpu_seconds: (st.utime + st.stime) as f64 / ticks,
            resident_bytes: st.rss.saturating_mul(procfs::page_size()),
            virtual_bytes: st.vsize,
            start_time: procfs::boot_time_secs()? as f64 + st.starttime as f64 / ticks,
        })
    }
}

#[cfg(not(target_os = "linux"))]
mod imp {
    use super::*;

    fn unsupported<T>() -> Result<T> {
        Err(anyhow::anyhow!("process statistics are only available on linux"))
    }

    pub fn open_fds() -> Result<usize> {
        unsupported()
    }
    pub fn io() -> Result<ProcIo> {
        unsupported()
    }
    pub fn limits() -> Result<ProcLimits> {
        unsupported()
    }
    pub fn stat() -> Result<ProcStat> {
        unsupported()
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
