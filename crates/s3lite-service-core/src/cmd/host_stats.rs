//! Host figures behind the admin realtime metrics, the memory-derived API limits and the update user agent: available
//! memory, CPU count, load average and CPU times (sysinfo; the per-state CPU times and the CPU model come from /proc
//! through the `procfs` crate and exist on Linux only).
#![warn(unused_must_use)]
use anyhow::Result;
use s3lite_admin_types::{AvgStat, TimesStat};

/// Memory that can be given to processes without swapping, in bytes (None when the system does not report it).
pub fn available_memory() -> Option<u64> {
    sysinfo::System::new()
        .ok()
        .map(|mut sys| {
            sys.refresh_memory_specifics(sysinfo::MemoryRefreshKind::nothing().with_ram());
            sys.available_memory()
        })
        .filter(|available| *available > 0)
}

/// Number of logical CPUs usable by the process.
pub fn logical_cpus() -> usize {
    std::thread::available_parallelism().map_or(1, std::num::NonZero::get)
}

/// 1, 5 and 15 minute load averages.
pub fn load_average() -> AvgStat {
    let l = sysinfo::System::load_average().unwrap_or_default();
    AvgStat { load1: l.one, load5: l.five, load15: l.fifteen }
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

pub fn cpu_times() -> Result<TimesStat> {
    use procfs::CurrentSI as _;
    procfs::KernelStats::current().map_err(anyhow::Error::from).map(|stats| {
        let total = stats.total;
        let tps = procfs::ticks_per_second() as f64;
        let secs = |v: u64| v as f64 / tps;
        let opt = |v: Option<u64>| secs(v.unwrap_or(0));
        TimesStat {
            cpu: "cpu-total".to_string(),
            user: secs(total.user),
            nice: secs(total.nice),
            system: secs(total.system),
            idle: secs(total.idle),
            iowait: opt(total.iowait),
            irq: opt(total.irq),
            softirq: opt(total.softirq),
            steal: opt(total.steal),
            guest: opt(total.guest),
            guest_nice: opt(total.guest_nice),
        }
    })
}

pub fn cpu_model() -> Option<CpuModel> {
    use procfs::Current as _;
    cpu_model_at(std::path::Path::new(procfs::CpuInfo::PATH))
}

pub(super) fn cpu_model_at(path: &std::path::Path) -> Option<CpuModel> {
    use procfs::FromRead as _;
    cpu_model_of(&procfs::CpuInfo::from_file(path).ok()?)
}

/// The model of the machine from a parsed cpuinfo: the two counts go over every processor, the five descriptive
/// fields come from the first processor. The reader moves a field that every processor names with the same value out of
/// the entry of the processor and keeps it with the shared fields, so a field is looked up in both places.
pub(crate) fn cpu_model_of(info: &procfs::CpuInfo) -> Option<CpuModel> {
    info.cpus.first().map(|_| {
        let field = |k: &str| info.get_field(0, k).unwrap_or_default().to_string();
        let distinct = |k: &str| {
            let values = info.cpus.iter().map(|c| c.get(k).cloned().unwrap_or_default());
            values.collect::<std::collections::HashSet<_>>().len()
        };
        CpuModel {
            total_cpus: distinct("physical id"),
            total_cores: distinct("core id"),
            vendor: field("vendor_id"),
            family: field("cpu family"),
            model: field("model"),
            stepping: field("stepping"),
            model_name: field("model name"),
        }
    })
}
