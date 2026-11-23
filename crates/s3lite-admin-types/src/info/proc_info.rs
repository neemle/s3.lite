// madmin-go health.go GetProcInfo on top of gopsutil process (linux):
// /proc/<pid>/{stat,status,statm,io,smaps_rollup,fd}.
use super::sysroot::sys_path;
use serde::{Deserialize, Serialize};

/// cpu.TimesStat as gopsutil's process.Times fills it (user, system, iowait; the rest stays zero).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProcTimesStat {
    #[serde(rename = "cpu")]
    pub cpu: String,
    #[serde(rename = "user")]
    pub user: f64,
    #[serde(rename = "system")]
    pub system: f64,
    #[serde(rename = "idle")]
    pub idle: f64,
    #[serde(rename = "nice")]
    pub nice: f64,
    #[serde(rename = "iowait")]
    pub iowait: f64,
    #[serde(rename = "irq")]
    pub irq: f64,
    #[serde(rename = "softirq")]
    pub softirq: f64,
    #[serde(rename = "steal")]
    pub steal: f64,
    #[serde(rename = "guest")]
    pub guest: f64,
    #[serde(rename = "guestNice")]
    pub guest_nice: f64,
}

/// process.IOCountersStat
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IOCountersStat {
    #[serde(rename = "readCount")]
    pub read_count: u64,
    #[serde(rename = "writeCount")]
    pub write_count: u64,
    #[serde(rename = "readBytes")]
    pub read_bytes: u64,
    #[serde(rename = "writeBytes")]
    pub write_bytes: u64,
}

/// process.MemoryInfoStat
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MemoryInfoStat {
    #[serde(rename = "rss")]
    pub rss: u64,
    #[serde(rename = "vms")]
    pub vms: u64,
    #[serde(rename = "hwm")]
    pub hwm: u64,
    #[serde(rename = "data")]
    pub data: u64,
    #[serde(rename = "stack")]
    pub stack: u64,
    #[serde(rename = "locked")]
    pub locked: u64,
    #[serde(rename = "swap")]
    pub swap: u64,
}

/// process.MemoryMapsStat
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MemoryMapsStat {
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "rss")]
    pub rss: u64,
    #[serde(rename = "size")]
    pub size: u64,
    #[serde(rename = "pss")]
    pub pss: u64,
    #[serde(rename = "sharedClean")]
    pub shared_clean: u64,
    #[serde(rename = "sharedDirty")]
    pub shared_dirty: u64,
    #[serde(rename = "privateClean")]
    pub private_clean: u64,
    #[serde(rename = "privateDirty")]
    pub private_dirty: u64,
    #[serde(rename = "referenced")]
    pub referenced: u64,
    #[serde(rename = "anonymous")]
    pub anonymous: u64,
    #[serde(rename = "swap")]
    pub swap: u64,
}

/// process.NumCtxSwitchesStat
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NumCtxSwitchesStat {
    #[serde(rename = "voluntary")]
    pub voluntary: i64,
    #[serde(rename = "involuntary")]
    pub involuntary: i64,
}

/// process.PageFaultsStat
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PageFaultsStat {
    #[serde(rename = "minorFaults")]
    pub minor_faults: u64,
    #[serde(rename = "majorFaults")]
    pub major_faults: u64,
    #[serde(rename = "childMinorFaults")]
    pub child_minor_faults: u64,
    #[serde(rename = "childMajorFaults")]
    pub child_major_faults: u64,
}

pub(crate) fn clock_ticks() -> f64 {
    let ticks = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    ticks.max(1) as f64
}

pub(crate) fn stat_u64(f: &[String], field: usize) -> u64 {
    f.get(field - 3).and_then(|value| value.parse().ok()).unwrap_or(0)
}

pub(crate) fn boot_time() -> u64 {
    let text = std::fs::read_to_string(sys_path("/proc/stat")).unwrap_or_default();
    text.lines().find_map(|line| line.strip_prefix("btime ")).and_then(|value| value.trim().parse().ok()).unwrap_or(0)
}

pub(crate) fn times_of(f: &[String]) -> ProcTimesStat {
    let ct = clock_ticks();
    ProcTimesStat {
        cpu: "cpu".to_string(),
        user: stat_u64(f, 14) as f64 / ct,
        system: stat_u64(f, 15) as f64 / ct,
        iowait: stat_u64(f, 42) as f64 / ct,
        ..Default::default()
    }
}

/// create time in milliseconds since the epoch, whole seconds like gopsutil.
pub(crate) fn create_time_of(f: &[String]) -> i64 {
    let secs = (stat_u64(f, 22) as f64 / clock_ticks()) as u64 + boot_time();
    secs as i64 * 1000
}

pub(crate) fn cpu_percent_of(f: &[String]) -> f64 {
    let created_ms = create_time_of(f);
    let since_epoch = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let now_ms = since_epoch.map(|duration| duration.as_millis() as i64).unwrap_or(0);
    let total = (now_ms - created_ms) as f64 / 1000.0;
    if total <= 0.0 {
        return 0.0;
    }
    100.0 * times_total(&times_of(f)) / total
}

pub(crate) fn memory_percent_of(rss: u64) -> f32 {
    (100.0 * rss as f64 / mem_total() as f64) as f32
}

pub(crate) fn times_total(times: &ProcTimesStat) -> f64 {
    times.user + times.system + times.idle + times.nice + times.iowait + times.irq + times.softirq + times.steal
}

pub(crate) fn parse_ids(value: Option<&String>) -> Vec<i32> {
    value.map(|text| text.split_whitespace().filter_map(|x| x.parse().ok()).collect()).unwrap_or_default()
}

pub(crate) fn page_size() -> u64 {
    let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    page_size.max(1) as u64
}

pub(crate) fn mem_total() -> u64 {
    let text = std::fs::read_to_string(sys_path("/proc/meminfo")).unwrap_or_default();
    let line = text.lines().find_map(|line| line.strip_prefix("MemTotal:"));
    let kb = line.and_then(|value| value.trim().trim_end_matches("kB").trim().parse::<u64>().ok());
    kb.unwrap_or(0) * 1024
}

/// gopsutil convertStatusChar
pub(crate) fn status_name(state: &str) -> String {
    match state.chars().next() {
        Some('R') => "running",
        Some('S') => "sleep",
        Some('D') => "blocked",
        Some('T') | Some('t') => "stop",
        Some('Z') => "zombie",
        Some('W') => "wait",
        Some('I') => "idle",
        Some('L') => "lock",
        _ => "",
    }
    .to_string()
}

pub(crate) fn user_name(uid: i32) -> String {
    let passwd = std::fs::read_to_string(sys_path("/etc/passwd")).unwrap_or_default();
    for line in passwd.lines() {
        let f: Vec<&str> = line.split(':').collect();
        if f.len() > 2 && f[2].parse::<i32>().ok() == Some(uid) {
            return f[0].to_string();
        }
    }
    "<non-root>".to_string()
}

/// One process of /proc: the files of `/proc/<pid>` read and parsed (the root of /proc is `sys_path`).
pub(crate) struct Process {
    pub(crate) pid: i32,
}
