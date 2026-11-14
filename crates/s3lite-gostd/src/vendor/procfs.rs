//! vendor shim `procfs` (owner: G4) -- stand-in for github.com/prometheus/procfs.
//! Pure std reader of /proc/self (Linux); other OSes get an error from Self_().
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

/// DefaultMountPoint is the common mount point of the proc filesystem.
pub const DefaultMountPoint: &str = "/proc";

/// Proc provides information about a running process.
#[derive(Debug, Clone, Default)]
pub struct Proc {
    /// The process ID.
    pub PID: i32,
    pub path: String,
}

/// Self_ returns a process for the current process (Go: procfs.Self()).
pub fn Self_() -> Result<Proc> {
    if !cfg!(target_os = "linux") {
        return Err(anyhow!("procfs is only supported on linux"));
    }
    NewProc(std::process::id() as i32)
}

/// NewProc returns a process for the given pid under /proc.
pub fn NewProc(pid: i32) -> Result<Proc> {
    let path = format!("{}/{}", DefaultMountPoint, pid);
    if !std::path::Path::new(&path).exists() {
        return Err(anyhow!("stat {}: no such file or directory", path));
    }
    Ok(Proc { PID: pid, path })
}

/// ProcIO models the content of /proc/<pid>/io.
#[derive(Debug, Clone, Default)]
pub struct ProcIO {
    /// Chars read.
    pub RChar: u64,
    /// Chars written.
    pub WChar: u64,
    /// Read syscalls.
    pub SyscR: u64,
    /// Write syscalls.
    pub SyscW: u64,
    /// Bytes read.
    pub ReadBytes: u64,
    /// Bytes written.
    pub WriteBytes: u64,
    /// Bytes written, but taking into account truncation.
    pub CancelledWriteBytes: i64,
}

/// ProcLimits seems to be the soft and hard limits of a process (Go ProcLimits holds soft limits).
/// "unlimited" is math.MaxUint64.
#[derive(Debug, Clone, Default)]
pub struct ProcLimits {
    pub CPUTime: u64,
    pub FileSize: u64,
    pub DataSize: u64,
    pub StackSize: u64,
    pub CoreFileSize: u64,
    pub ResidentSet: u64,
    pub Processes: u64,
    pub OpenFiles: u64,
    pub LockedMemory: u64,
    pub AddressSpace: u64,
    pub FileLocks: u64,
    pub PendingSignals: u64,
    pub MsqqueueSize: u64,
    pub NicePriority: u64,
    pub RealtimePriority: u64,
    pub RealtimeTimeout: u64,
}

/// ProcStat provides status information about the process,
/// read from /proc/[pid]/stat.
#[derive(Debug, Clone, Default)]
pub struct ProcStat {
    pub PID: i32,
    pub Comm: String,
    pub State: String,
    pub PPID: i32,
    pub PGRP: i32,
    pub Session: i32,
    pub TTY: i32,
    pub TPGID: i32,
    pub Flags: u32,
    pub MinFlt: u32,
    pub CMinFlt: u32,
    pub MajFlt: u32,
    pub CMajFlt: u32,
    /// Amount of time that this process has been scheduled in user mode, measured in clock ticks.
    pub UTime: u32,
    /// Amount of time that this process has been scheduled in kernel mode, measured in clock ticks.
    pub STime: u32,
    pub CUTime: i32,
    pub CSTime: i32,
    pub Priority: i32,
    pub Nice: i32,
    pub NumThreads: i32,
    pub ITRealValue: i32,
    /// The time the process started after system boot, in clock ticks.
    pub Starttime: u64,
    /// Virtual memory size in bytes.
    pub VSize: u32,
    /// Resident set size in pages.
    pub RSS: i32,
    pub Rlim: u32,
    pub Processor: u32,
    pub RTPriority: u32,
    pub Policy: u32,
    pub DelayAcctBlkIOTicks: u64,
    // not part of the Go struct: needed to compute values
    vsize64: u64,
    utime64: u64,
    stime64: u64,
}

fn clockTicks() -> f64 {
    #[cfg(unix)]
    {
        let t = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
        if t > 0 {
            return t as f64;
        }
    }
    100.0
}

fn pageSize() -> i64 {
    #[cfg(unix)]
    {
        let t = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        if t > 0 {
            return t as i64;
        }
    }
    4096
}

fn bootTime() -> Result<u64> {
    let s = std::fs::read_to_string(format!("{}/stat", DefaultMountPoint))?;
    for line in s.lines() {
        if let Some(rest) = line.strip_prefix("btime ") {
            return Ok(rest.trim().parse::<u64>()?);
        }
    }
    Err(anyhow!("couldn't find btime in /proc/stat"))
}

impl ProcStat {
    /// VirtualMemory returns the virtual memory size in bytes.
    pub fn VirtualMemory(&self) -> u64 {
        self.vsize64
    }

    /// ResidentMemory returns the resident memory size in bytes.
    pub fn ResidentMemory(&self) -> i64 {
        (self.RSS as i64) * pageSize()
    }

    /// StartTime returns the unix timestamp of the process in seconds.
    pub fn StartTime(&self) -> Result<f64> {
        let bt = bootTime()?;
        Ok(bt as f64 + (self.Starttime as f64 / clockTicks()))
    }

    /// CPUTime returns the total CPU user and system time in seconds.
    pub fn CPUTime(&self) -> f64 {
        (self.utime64 + self.stime64) as f64 / clockTicks()
    }
}

impl Proc {
    /// Stat returns the current status information of the process.
    pub fn Stat(&self) -> Result<ProcStat> {
        let data = std::fs::read_to_string(format!("{}/stat", self.path))?;
        // comm is parenthesised and may contain spaces / parens
        let l = data.find('(').ok_or_else(|| anyhow!("unexpected format in /proc/{}/stat", self.PID))?;
        let r = data.rfind(')').ok_or_else(|| anyhow!("unexpected format in /proc/{}/stat", self.PID))?;
        let mut s = ProcStat::default();
        s.PID = data[..l].trim().parse::<i32>().unwrap_or(self.PID);
        s.Comm = data[l + 1..r].to_string();
        let f: Vec<&str> = data[r + 1..].split_whitespace().collect();
        // f[0] is field 3 (state)
        if f.len() < 22 {
            return Err(anyhow!("unexpected number of fields in /proc/{}/stat", self.PID));
        }
        let i = |n: usize| -> i64 { f[n - 3].parse::<i64>().unwrap_or(0) };
        let u = |n: usize| -> u64 { f[n - 3].parse::<u64>().unwrap_or(0) };
        s.State = f[0].to_string();
        s.PPID = i(4) as i32;
        s.PGRP = i(5) as i32;
        s.Session = i(6) as i32;
        s.TTY = i(7) as i32;
        s.TPGID = i(8) as i32;
        s.Flags = u(9) as u32;
        s.MinFlt = u(10) as u32;
        s.CMinFlt = u(11) as u32;
        s.MajFlt = u(12) as u32;
        s.CMajFlt = u(13) as u32;
        s.UTime = u(14) as u32;
        s.STime = u(15) as u32;
        s.utime64 = u(14);
        s.stime64 = u(15);
        s.CUTime = i(16) as i32;
        s.CSTime = i(17) as i32;
        s.Priority = i(18) as i32;
        s.Nice = i(19) as i32;
        s.NumThreads = i(20) as i32;
        s.ITRealValue = i(21) as i32;
        s.Starttime = u(22);
        if f.len() >= 24 {
            s.vsize64 = u(23);
            s.VSize = s.vsize64 as u32;
            s.RSS = i(24) as i32;
        }
        Ok(s)
    }

    /// IO creates a new ProcIO instance from a given Proc instance.
    pub fn IO(&self) -> Result<ProcIO> {
        let data = std::fs::read_to_string(format!("{}/io", self.path))?;
        let mut pio = ProcIO::default();
        for line in data.lines() {
            let mut it = line.splitn(2, ':');
            let k = it.next().unwrap_or("").trim();
            let v = it.next().unwrap_or("").trim();
            match k {
                "rchar" => pio.RChar = v.parse().unwrap_or(0),
                "wchar" => pio.WChar = v.parse().unwrap_or(0),
                "syscr" => pio.SyscR = v.parse().unwrap_or(0),
                "syscw" => pio.SyscW = v.parse().unwrap_or(0),
                "read_bytes" => pio.ReadBytes = v.parse().unwrap_or(0),
                "write_bytes" => pio.WriteBytes = v.parse().unwrap_or(0),
                "cancelled_write_bytes" => pio.CancelledWriteBytes = v.parse().unwrap_or(0),
                _ => {}
            }
        }
        Ok(pio)
    }

    /// Limits returns the current soft limits of the process.
    pub fn Limits(&self) -> Result<ProcLimits> {
        let data = std::fs::read_to_string(format!("{}/limits", self.path))?;
        let mut l = ProcLimits::default();
        for line in data.lines().skip(1) {
            // "Max open files            1024                 1048576              files"
            let lower = line.to_lowercase();
            let (name, rest) = match lower.find("max ") {
                Some(_) => {
                    // name ends at the first run of 2+ spaces
                    let idx = line.find("  ").unwrap_or(line.len());
                    (line[..idx].trim().to_lowercase(), line[idx..].trim())
                }
                None => continue,
            };
            let soft = rest.split_whitespace().next().unwrap_or("");
            let v: u64 = if soft == "unlimited" { u64::MAX } else { soft.parse().unwrap_or(0) };
            match name.as_str() {
                "max cpu time" => l.CPUTime = v,
                "max file size" => l.FileSize = v,
                "max data size" => l.DataSize = v,
                "max stack size" => l.StackSize = v,
                "max core file size" => l.CoreFileSize = v,
                "max resident set" => l.ResidentSet = v,
                "max processes" => l.Processes = v,
                "max open files" => l.OpenFiles = v,
                "max locked memory" => l.LockedMemory = v,
                "max address space" => l.AddressSpace = v,
                "max file locks" => l.FileLocks = v,
                "max pending signals" => l.PendingSignals = v,
                "max msgqueue size" => l.MsqqueueSize = v,
                "max nice priority" => l.NicePriority = v,
                "max realtime priority" => l.RealtimePriority = v,
                "max realtime timeout" => l.RealtimeTimeout = v,
                _ => {}
            }
        }
        Ok(l)
    }

    /// FileDescriptorsLen returns the number of currently open file descriptors of
    /// a process.
    pub fn FileDescriptorsLen(&self) -> Result<usize> {
        let mut n = 0usize;
        for e in std::fs::read_dir(format!("{}/fd", self.path))? {
            e?;
            n += 1;
        }
        Ok(n)
    }
}
