//! Host figures behind the admin realtime metrics, the memory-derived API limits and the update user agent: available
//! memory, CPU count, load average and CPU times (sysinfo; the per-state CPU times and the CPU model come from /proc
//! through the `procfs` crate and exist on Linux only).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use anyhow::Result;
use s3lite_madmin::{AvgStat, TimesStat};

/// Memory that can be given to processes without swapping, in bytes (None when the system does not report it).
pub fn available_memory() -> Option<u64> {
    let mut sys = sysinfo::System::new();
    sys.refresh_memory_specifics(sysinfo::MemoryRefreshKind::nothing().with_ram());
    Some(sys.available_memory()).filter(|v| *v > 0)
}

/// Number of logical CPUs usable by the process.
pub fn logical_cpus() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

/// 1, 5 and 15 minute load averages.
pub fn load_average() -> AvgStat {
    let l = sysinfo::System::load_average();
    AvgStat { Load1: l.one, Load5: l.five, Load15: l.fifteen }
}

/// The CPU model the update user agent reports (first processor; counts over all processors).
#[derive(Debug, Clone, Default)]
pub struct CpuModel {
    pub total_cpus: usize,
    pub total_cores: usize,
    pub vendor: String,
    pub family: String,
    pub model: String,
    pub stepping: String,
    pub model_name: String,
}

#[cfg(target_os = "linux")]
pub fn cpu_times() -> Result<TimesStat> {
    use procfs::CurrentSI as _;
    let total = procfs::KernelStats::current()?.total;
    let tps = procfs::ticks_per_second() as f64;
    let secs = |v: u64| v as f64 / tps;
    let opt = |v: Option<u64>| secs(v.unwrap_or(0));
    Ok(TimesStat {
        CPU: "cpu-total".to_string(),
        User: secs(total.user),
        Nice: secs(total.nice),
        System: secs(total.system),
        Idle: secs(total.idle),
        Iowait: opt(total.iowait),
        Irq: opt(total.irq),
        Softirq: opt(total.softirq),
        Steal: opt(total.steal),
        Guest: opt(total.guest),
        GuestNice: opt(total.guest_nice),
    })
}

#[cfg(not(target_os = "linux"))]
pub fn cpu_times() -> Result<TimesStat> {
    Err(anyhow::anyhow!("cpu times are only available on linux"))
}

#[cfg(target_os = "linux")]
pub fn cpu_model() -> Option<CpuModel> {
    use procfs::Current as _;
    let info = procfs::CpuInfo::current().ok()?;
    let first = info.cpus.first()?;
    let field = |k: &str| first.get(k).cloned().unwrap_or_default();
    let distinct = |k: &str| {
        let values = info.cpus.iter().map(|c| c.get(k).cloned().unwrap_or_default());
        values.collect::<std::collections::HashSet<_>>().len()
    };
    Some(CpuModel {
        total_cpus: distinct("physical id"),
        total_cores: distinct("core id"),
        vendor: field("vendor_id"),
        family: field("cpu family"),
        model: field("model"),
        stepping: field("stepping"),
        model_name: field("model name"),
    })
}

#[cfg(not(target_os = "linux"))]
pub fn cpu_model() -> Option<CpuModel> {
    None
}
