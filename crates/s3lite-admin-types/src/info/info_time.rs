use std::time::Duration as StdDuration;
use crate::logger::{
    LOG_KIND_ALL, LOG_KIND_APPLICATION, LOG_KIND_ERROR, LOG_KIND_EVENT, LOG_KIND_FATAL,
    LOG_KIND_INFO, LOG_KIND_SRV, LOG_KIND_WARNING, LOG_MASK_ALL, LOG_MASK_APPLICATION,
    LOG_MASK_ERROR, LOG_MASK_EVENT, LOG_MASK_FATAL, LOG_MASK_INFO, LOG_MASK_SRV, LOG_MASK_WARNING,
    LogKind, LogMask,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use crate::misc::TargetIDStatus;
use s3lite_time::Timestamp;
use crate::info::sysroot::sys_path;
use std::io;
use std::path::Path;
use crate::info::sys_info::cstr;
use crate::info::proc_info::ProcInfo;
use crate::info::net_settings::NetSettings;
use crate::info::net_info::NetInfo;
use crate::info::res::Res;
use crate::info::ethtool_channels::EthtoolChannels;
use crate::info::ethtool::Ethtool;
use crate::info::proc_times_stat::ProcTimesStat;
use crate::info::process::Process;

pub(crate) fn fill_net_info(et: &dyn Ethtool, iface: &str, ni: &mut NetInfo) {
    let di = match et.drvinfo(iface) {
        Ok(di) => di,
        Err(error) => {
            ni.node_common.error = format!("Error getting driver info for {iface}: {error}");
            return;
        }
    };
    ni.driver = cstr(&di.driver);
    ni.firmware_version = cstr(&di.fw_version);
    let ring = match et.ring(iface) {
        Ok(ring) => ring,
        Err(error) => {
            ni.node_common.error = format!("Error getting ring parameters for {iface}: {error}");
            return;
        }
    };
    let mut settings = NetSettings {
        rx_max_pending: ring.rx_max_pending,
        tx_max_pending: ring.tx_max_pending,
        rx_pending: ring.rx_pending,
        tx_pending: ring.tx_pending,
        ..Default::default()
    };
    let ch = et.channels(iface).unwrap_or_else(|error| {
        ni.node_common.error = format!("Error getting channels for {iface}: {error}");
        EthtoolChannels::default()
    });
    settings.combined_count = ch.combined_count;
    settings.max_combined = ch.max_combined;
    ni.settings = Some(settings);
}

pub(super) fn clock_ticks() -> f64 {
    let ticks = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    ticks.max(1) as f64
}

pub(super) fn stat_u64(f: &[String], field: usize) -> u64 {
    f.get(field - 3).and_then(|value| value.parse().ok()).unwrap_or(0)
}

pub(super) fn boot_time() -> u64 {
    let text = std::fs::read_to_string(sys_path("/proc/stat")).unwrap_or_default();
    text.lines().find_map(|line| line.strip_prefix("btime ")).and_then(|value| value.trim().parse().ok()).unwrap_or(0)
}

pub(super) fn times_of(f: &[String]) -> ProcTimesStat {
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
pub(super) fn create_time_of(f: &[String]) -> i64 {
    let secs = (stat_u64(f, 22) as f64 / clock_ticks()) as u64 + boot_time();
    secs as i64 * 1000
}

pub(super) fn cpu_percent_of(f: &[String]) -> f64 {
    let created_ms = create_time_of(f);
    let since_epoch = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let now_ms = since_epoch.map(|duration| duration.as_millis() as i64).unwrap_or(0);
    let total = (now_ms - created_ms) as f64 / 1000.0;
    if total <= 0.0 {
        return 0.0;
    }
    100.0 * times_total(&times_of(f)) / total
}

pub(super) fn memory_percent_of(rss: u64) -> f32 {
    (100.0 * rss as f64 / mem_total() as f64) as f32
}

pub(super) fn times_total(times: &ProcTimesStat) -> f64 {
    times.user + times.system + times.idle + times.nice + times.iowait + times.irq + times.softirq + times.steal
}

pub(super) fn parse_ids(value: Option<&String>) -> Vec<i32> {
    value.map(|text| text.split_whitespace().filter_map(|x| x.parse().ok()).collect()).unwrap_or_default()
}

pub(super) fn page_size() -> u64 {
    let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    page_size.max(1) as u64
}

pub(super) fn mem_total() -> u64 {
    let text = std::fs::read_to_string(sys_path("/proc/meminfo")).unwrap_or_default();
    let line = text.lines().find_map(|line| line.strip_prefix("MemTotal:"));
    let kb = line.and_then(|value| value.trim().trim_end_matches("kB").trim().parse::<u64>().ok());
    kb.unwrap_or(0) * 1024
}

/// gopsutil convertStatusChar
pub(super) fn status_name(state: &str) -> String {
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

pub(super) fn user_name(uid: i32) -> String {
    let passwd = std::fs::read_to_string(sys_path("/etc/passwd")).unwrap_or_default();
    for line in passwd.lines() {
        let f: Vec<&str> = line.split(':').collect();
        if f.len() > 2 && f[2].parse::<i32>().ok() == Some(uid) {
            return f[0].to_string();
        }
    }
    "<non-root>".to_string()
}

/// GetProcInfo returns current s3.lite process information.
pub async fn get_proc_info<C: ?Sized>(_ctx: &C, address: &str) -> ProcInfo {
    proc_info(address)
}

fn proc_info(address: &str) -> ProcInfo {
    let process = Process::new(std::process::id() as i32);
    let mut info = ProcInfo::default();
    info.node_common.addr = address.to_string();
    info.pid = process.pid;
    let steps: [fn(&Process, &mut ProcInfo) -> Res<()>; 4] = [Process::fill_identity, Process::fill_resources, Process::fill_counters, Process::fill_owner];
    for step in steps {
        if let Err(error) = step(&process, &mut info) {
            info.node_common.error = error;
            return info;
        }
    }
    info
}
